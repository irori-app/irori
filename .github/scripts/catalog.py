#!/usr/bin/env python3
"""Searchable O(1) workspace catalog and human crate index generator for Irori.

Provides fast, deterministic, stdlib-only discovery for AI coding agents and
human contributors without reading 40+ KB architecture tables into context:

    python3 .github/scripts/catalog.py search <term> [--layer core|ui|services|all]
    python3 .github/scripts/catalog.py suggest-diff [--base <sha>] [--head <sha>]
    python3 .github/scripts/catalog.py crate <name>
    python3 .github/scripts/catalog.py hubs
    python3 .github/scripts/catalog.py --write-index
    python3 .github/scripts/catalog.py --check-index
    python3 .github/scripts/catalog.py --dump-json <path>
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import check_architecture as arch  # noqa: E402

CRATE_INDEX_REL = "docs/CRATE_INDEX.md"
LEAF_WARN_LOC = 20_000
HUB_CRATES = (
    "crates/core",
    "crates/runtime",
    "crates/services",
    "crates/ui",
    "crates/irori",
)

LAYER_ORDER = (
    ("1. Foundation and Transfer", "foundation"),
    ("2. Protocol, Archive, and Companion Crates", "protocols"),
    ("3. Runtime and Domain Engines", "domain"),
    ("4a. Store Adapters", "stores"),
    ("4b. Backend Facade and Service Satellites", "services"),
    ("5a. Shared UI Primitives and Bridges", "ui"),
    ("5b. Feature Crates", "features"),
    ("5c. Shell and Standalone Helpers", "shell"),
)

LAYER_FILTER_GROUPS: dict[str, frozenset[str]] = {
    "core": frozenset({
        "crates/core",
        "crates/core-io",
        "crates/settings-schema",
        "crates/secrets",
        "crates/helper-ipc",
        "crates/rich-text",
        "crates/depot",
    }),
    "ui": frozenset({
        "crates/ui-kit",
        "crates/ui-desktop",
        "crates/ui",
        "crates/ui-dialogs",
        "crates/ui-bigpicture",
        "crates/prefix-ui",
        "crates/settings-registry",
    }),
    "services": arch.LAYER_4_SERVICES,
}

PUB_SYMBOL_RE = re.compile(
    r"^[ \t]*pub\s+"
    r"(?P<quals>(?:(?:async|const|unsafe)\s+)*)"
    r"(?P<kind>fn|struct|enum|trait|type)\s+"
    r"(?P<name>[A-Za-z_][A-Za-z0-9_]*)"
    r"(?P<rest>[^\n{;]*)",
)
ANY_FN_RE = re.compile(
    r"^[ \t]*(?:pub(?:\([^)]*\))?\s+)?(?:(?:async|const|unsafe)\s+)*fn\s+"
    r"(?P<name>[A-Za-z_][A-Za-z0-9_]*)\s*(?:<[^>]*>)?\s*\((?P<params>[^)]*)\)"
    r"(?:\s*->\s*(?P<ret>[^{;\n]+))?"
)
TYPE_IDENT_RE = re.compile(r"\b[A-Z][A-Za-z0-9_]*\b|\b(?:str|bool|usize|isize|u8|u16|u32|u64|i32|i64|f32|f64)\b")
WORD_SPLIT_RE = re.compile(r"[a-z0-9]+")

TRIVIAL_FN_WORDS = frozenset({
    "new", "get", "set", "with", "from", "into", "for", "the", "and", "to",
    "of", "in", "on", "is", "has", "can", "try", "do", "run", "make", "build",
    "create", "init", "default", "fmt", "clone", "drop", "render", "view",
    "handle", "update", "load", "save", "read", "write", "open", "close",
    "check", "parse", "format", "helper", "impl", "inner", "item", "data",
    "value", "state", "info", "config", "options", "params", "args", "ctx",
})
TRIVIAL_FN_NAMES = frozenset({
    "new", "default", "fmt", "from", "try_from", "into", "clone", "drop",
    "render", "register", "main", "eq", "cmp", "partial_cmp", "hash", "deref",
    "as_ref", "build", "init", "update", "reset", "clear",
})


@dataclass(frozen=True)
class CrateRecord:
    rel_dir: str
    package: str
    layer_id: str
    layer_label: str
    summary: str
    prod_lines: int
    fan_in: tuple[str, ...]
    fan_out: tuple[str, ...]
    pub_fn_count: int
    pub_api_count: int


@dataclass(frozen=True)
class SymbolEntry:
    rel_file: str
    line: int
    crate_dir: str
    package: str
    layer_id: str
    kind: str
    name: str
    signature: str
    doc: str
    type_sig: tuple[str, ...]


def classify_layer(rel_dir: str) -> tuple[str, str]:
    """Return ``(layer_id, layer_label)`` for an active crate directory."""
    if rel_dir in arch.LAYER_1_ZERO or rel_dir in arch.LAYER_1_CORE_EXT or rel_dir in arch.LAYER_1_DEPOT:
        return "foundation", "1. Foundation and Transfer"
    if rel_dir in arch.LAYER_2_PROTOCOL:
        return "protocols", "2. Protocol, Archive, and Companion Crates"
    if rel_dir in arch.LAYER_3_DOMAIN:
        return "domain", "3. Runtime and Domain Engines"
    if rel_dir in arch.LAYER_4_STORE_ADAPTERS or rel_dir.startswith("crates/store-"):
        return "stores", "4a. Store Adapters"
    if rel_dir in arch.LAYER_4_SERVICES or rel_dir.startswith("crates/services"):
        return "services", "4b. Backend Facade and Service Satellites"
    if rel_dir in arch.LAYER_5_UI_KIT or rel_dir in arch.LAYER_5_UI or rel_dir in arch.LAYER_5_UI_BP:
        return "ui", "5a. Shared UI Primitives and Bridges"
    if rel_dir.startswith("crates/feature-"):
        return "features", "5b. Feature Crates"
    if rel_dir in arch.LAYER_5_SHELL or rel_dir in arch.LAYER_5_STANDALONE:
        return "shell", "5c. Shell and Standalone Helpers"
    return "unassigned", "Unassigned"


def _sanitize_markdown_cell(text: str) -> str:
    """Keep generated table cells compliant with check_agent_docs.py prose rules."""
    cleaned = text.replace("\u2014", ", ").replace("\u2013", "-")
    cleaned = cleaned.replace("|", "/")
    cleaned = re.sub(r"\s+", " ", cleaned).strip()
    if len(cleaned) > 180:
        cleaned = cleaned[:177].rstrip()
        if cleaned.count("`") % 2 == 1:
            last_bt = cleaned.rfind("`")
            if last_bt != -1:
                cleaned = cleaned[:last_bt].rstrip()
        cleaned += "..."
    return cleaned or "No module summary."


def extract_crate_summary(crate_dir: Path) -> str:
    """Read the first summary sentence from ``src/lib.rs`` or ``src/main.rs`` ``//!`` docs."""
    for entry_name in ("lib.rs", "main.rs"):
        entry = crate_dir / "src" / entry_name
        if not entry.is_file():
            continue
        try:
            lines = entry.read_text(encoding="utf-8", errors="replace").splitlines()
        except OSError:
            continue
        doc_lines: list[str] = []
        for raw in lines:
            stripped = raw.strip()
            if not stripped:
                if doc_lines:
                    break
                continue
            if stripped.startswith("#!["):
                continue
            if stripped.startswith("//!"):
                content = stripped[3:].strip()
                if not content:
                    if doc_lines:
                        break
                    continue
                if content.startswith("#") and doc_lines:
                    break
                doc_lines.append(content.lstrip("# ").strip())
                if content.endswith(".") and len(" ".join(doc_lines)) >= 40:
                    break
                continue
            if stripped.startswith("//"):
                continue
            break
        if doc_lines:
            return _sanitize_markdown_cell(" ".join(doc_lines))
    return "No module summary."


def _count_crate_prod_lines(root: Path, rel_crate: str) -> tuple[int, int, int]:
    """Return ``(prod_lines, pub_fn_count, pub_api_count)`` for ``rel_crate``."""
    src_dir = root / rel_crate / "src"
    if not src_dir.is_dir():
        return 0, 0, 0
    total_lines = 0
    pub_fns = 0
    pub_api = 0
    for rs_file in sorted(src_dir.rglob("*.rs")):
        rel = rs_file.relative_to(root).as_posix()
        if arch._is_test_path(rel):
            continue
        try:
            raw = rs_file.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        total_lines += len(raw.splitlines())
        prod = arch._strip_test_items(arch._strip_comments_and_strings(raw))
        pub_fns += len(arch.SERVICES_PUB_FN_RE.findall(prod))
        pub_api += len(arch.PUB_API_ITEM_RE.findall(prod))
    return total_lines, pub_fns, pub_api


def load_crate_records(root: Path) -> tuple[list[CrateRecord], list[tuple[str, str, str]]]:
    """Return ``(active_records, excluded_records)`` for the workspace."""
    problems: list[str] = []
    pkgs, deps_map, _manifests, root_toml = arch._load_active_crates(root, problems)
    excluded_dirs = sorted(
        {
            Path(p).as_posix().rstrip("/")
            for p in root_toml.get("workspace", {}).get("exclude", [])
        }
    )

    active_pkgs = set(pkgs.values())
    pkg_to_rel = {pkg: rel for rel, pkg in pkgs.items()}
    fan_in_map: dict[str, set[str]] = {rel: set() for rel in pkgs}
    fan_out_map: dict[str, set[str]] = {rel: set() for rel in pkgs}
    for rel, deps in deps_map.items():
        for dep in deps & active_pkgs:
            if dep != pkgs[rel]:
                dep_rel = pkg_to_rel[dep]
                fan_out_map[rel].add(dep_rel)
                fan_in_map[dep_rel].add(rel)

    records: list[CrateRecord] = []
    for rel in sorted(pkgs):
        pkg = pkgs[rel]
        layer_id, layer_label = classify_layer(rel)
        summary = extract_crate_summary(root / rel)
        prod_lines, pub_fn_count, pub_api_count = _count_crate_prod_lines(root, rel)
        records.append(
            CrateRecord(
                rel_dir=rel,
                package=pkg,
                layer_id=layer_id,
                layer_label=layer_label,
                summary=summary,
                prod_lines=prod_lines,
                fan_in=tuple(sorted(fan_in_map[rel])),
                fan_out=tuple(sorted(fan_out_map[rel])),
                pub_fn_count=pub_fn_count,
                pub_api_count=pub_api_count,
            )
        )

    excluded_records: list[tuple[str, str, str]] = []
    for ex_rel in excluded_dirs:
        ex_dir = root / ex_rel
        manifest = ex_dir / "Cargo.toml"
        if not ex_dir.is_dir() or not manifest.is_file():
            continue
        try:
            data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        except (OSError, tomllib.TOMLDecodeError):
            continue
        ex_pkg = str(data.get("package", {}).get("name") or ex_dir.name)
        desc = str(data.get("package", {}).get("description") or "").strip()
        if not desc:
            desc = extract_crate_summary(ex_dir)
        excluded_records.append((ex_rel, ex_pkg, _sanitize_markdown_cell(desc)))

    return records, excluded_records


def _extract_doc_for_line(raw_lines: list[str], line_idx: int) -> str:
    """Return the first ``///`` doc line directly above ``line_idx`` (0-based)."""
    collected: list[str] = []
    idx = line_idx - 1
    while idx >= 0:
        s = raw_lines[idx].strip()
        if s.startswith("///"):
            text = s[3:].strip()
            if text:
                collected.append(text)
            idx -= 1
            continue
        if s.startswith("#[") or not s:
            idx -= 1
            continue
        break
    if not collected:
        return ""
    collected.reverse()
    return _sanitize_markdown_cell(collected[0])


def _extract_signature(raw_lines: list[str], start_idx: int) -> str:
    """Collapse a multi-line item signature up to its opening ``{`` or ``;``."""
    parts: list[str] = []
    for idx in range(start_idx, min(start_idx + 6, len(raw_lines))):
        line = raw_lines[idx].split("//", 1)[0].strip()
        if not line:
            continue
        for stopper in ("{", ";"):
            if stopper in line:
                head = line.split(stopper, 1)[0].strip()
                if head:
                    parts.append(head)
                return re.sub(r"\s+", " ", " ".join(parts)).strip()
        parts.append(line)
    return re.sub(r"\s+", " ", " ".join(parts)).strip()


def _normalize_type_tokens(sig: str) -> tuple[str, ...]:
    """Extract normalized type names from a Rust function signature."""
    paren_pos = sig.find("(")
    if paren_pos == -1:
        return ()
    tail = sig[paren_pos:]
    return tuple(sorted(set(TYPE_IDENT_RE.findall(tail))))


def index_public_symbols(
    root: Path,
    *,
    layer: str = "all",
    crate_filter: frozenset[str] | None = None,
) -> list[SymbolEntry]:
    """Index public symbols across active workspace crates (skipping tests and excluded crates)."""
    problems: list[str] = []
    pkgs, _deps, _mans, _rt = arch._load_active_crates(root, problems)
    allowed_crates: set[str]
    if crate_filter is not None:
        allowed_crates = set(crate_filter) & set(pkgs)
    elif layer in LAYER_FILTER_GROUPS:
        allowed_crates = set(LAYER_FILTER_GROUPS[layer]) & set(pkgs)
    else:
        allowed_crates = set(pkgs)

    entries: list[SymbolEntry] = []
    for rel_crate in sorted(allowed_crates):
        pkg = pkgs[rel_crate]
        layer_id, _ = classify_layer(rel_crate)
        src_dir = root / rel_crate / "src"
        if not src_dir.is_dir():
            continue
        for rs_file in sorted(src_dir.rglob("*.rs")):
            rel_file = rs_file.relative_to(root).as_posix()
            if arch._is_test_path(rel_file):
                continue
            try:
                raw = rs_file.read_text(encoding="utf-8", errors="replace")
            except OSError:
                continue
            raw_lines = raw.splitlines()
            prod = arch._strip_test_items(arch._strip_comments_and_strings(raw))
            prod_lines = prod.splitlines()
            for idx, line in enumerate(prod_lines):
                match = PUB_SYMBOL_RE.match(line)
                if not match:
                    continue
                kind = match.group("kind")
                name = match.group("name")
                sig = _extract_signature(raw_lines, idx)
                doc = _extract_doc_for_line(raw_lines, idx)
                type_sig = _normalize_type_tokens(sig) if kind == "fn" else ()
                entries.append(
                    SymbolEntry(
                        rel_file=rel_file,
                        line=idx + 1,
                        crate_dir=rel_crate,
                        package=pkg,
                        layer_id=layer_id,
                        kind=kind,
                        name=name,
                        signature=sig,
                        doc=doc,
                        type_sig=type_sig,
                    )
                )
    return entries


def search_symbols(
    root: Path,
    term: str,
    *,
    layer: str = "all",
    limit: int = 40,
) -> list[SymbolEntry]:
    """Search public primitives by name, path, signature, or doc summary."""
    needle = term.strip().lower()
    if not needle:
        return []
    entries = index_public_symbols(root, layer=layer)
    priority_crates = (
        LAYER_FILTER_GROUPS["core"]
        | LAYER_FILTER_GROUPS["ui"]
        | LAYER_FILTER_GROUPS["services"]
    )
    scored: list[tuple[int, str, int, SymbolEntry]] = []
    for entry in entries:
        name_lower = entry.name.lower()
        sig_lower = entry.signature.lower()
        doc_lower = entry.doc.lower()
        file_lower = entry.rel_file.lower()
        if needle == name_lower:
            rank = 0
        elif name_lower.startswith(needle):
            rank = 1
        elif needle in name_lower:
            rank = 2
        elif needle in file_lower:
            rank = 3
        elif needle in sig_lower:
            rank = 4
        elif needle in doc_lower:
            rank = 5
        else:
            continue
        layer_bias = 0 if entry.crate_dir in priority_crates else 10
        scored.append((rank + layer_bias, entry.rel_file, entry.line, entry))

    scored.sort(key=lambda item: (item[0], item[1], item[2]))
    return [item[3] for item in scored[:limit]]


def _name_words(name: str) -> set[str]:
    return {w for w in WORD_SPLIT_RE.findall(name.lower()) if len(w) >= 3 and w not in TRIVIAL_FN_WORDS}


def parse_added_functions_from_diff(diff_text: str) -> list[tuple[str, str, str]]:
    """Extract ``(rel_file, fn_name, sig)`` for added functions in feature/store diffs."""
    results: list[tuple[str, str, str]] = []
    current_file: str | None = None
    in_cfg_test = False
    for raw_line in diff_text.splitlines():
        if raw_line.startswith("+++ b/"):
            current_file = raw_line[6:].strip().replace("\\", "/")
            in_cfg_test = False
            continue
        if not current_file:
            continue
        if not (
            current_file.startswith("crates/feature-")
            or current_file.startswith("crates/store-")
        ):
            continue
        if not current_file.endswith(".rs") or arch._is_test_path(current_file):
            continue
        if raw_line.startswith("@@"):
            in_cfg_test = False
            continue
        if not raw_line.startswith("+") or raw_line.startswith("+++"):
            continue
        added = raw_line[1:]
        stripped = added.strip()
        if stripped.startswith("#[cfg(test)]"):
            in_cfg_test = True
            continue
        if in_cfg_test:
            continue
        match = ANY_FN_RE.match(added)
        if match:
            name = match.group("name")
            if name in TRIVIAL_FN_NAMES or name.startswith("test_"):
                continue
            results.append((current_file, name, stripped.split("{", 1)[0].strip()))
    return results


def suggest_reuse_for_diff(
    root: Path,
    *,
    base_sha: str | None = None,
    head_sha: str | None = None,
    diff_text: str | None = None,
) -> list[str]:
    """Compare added functions in feature/store crates against core/ui-kit/ui primitives."""
    if diff_text is None:
        cmd = ["git", "diff", "-U0"]
        if base_sha and head_sha:
            cmd.append(f"{base_sha}...{head_sha}")
        elif base_sha:
            cmd.append(base_sha)
        else:
            cmd.append("HEAD")
        cmd.extend(["--", "crates/"])
        try:
            proc = subprocess.run(
                cmd,
                cwd=root,
                check=True,
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
            )
            diff_text = proc.stdout
        except (OSError, subprocess.SubprocessError):
            return []

    added_fns = parse_added_functions_from_diff(diff_text)
    if not added_fns:
        return []

    primitive_crates = frozenset({
        "crates/core",
        "crates/core-io",
        "crates/settings-schema",
        "crates/ui-kit",
        "crates/ui-desktop",
        "crates/ui",
        "crates/ui-dialogs",
        "crates/ui-bigpicture",
    })
    primitives = [
        sym
        for sym in index_public_symbols(root, crate_filter=primitive_crates)
        if sym.kind == "fn" and sym.name not in TRIVIAL_FN_NAMES
    ]
    if not primitives:
        return []

    by_exact_name: dict[str, list[SymbolEntry]] = {}
    prim_meta: list[tuple[SymbolEntry, set[str], set[str]]] = []
    for sym in primitives:
        by_exact_name.setdefault(sym.name.lower(), []).append(sym)
        prim_meta.append((sym, _name_words(sym.name), set(sym.type_sig)))

    suggestions: list[str] = []
    seen_pairs: set[tuple[str, str, str]] = set()
    for rel_file, fn_name, sig in added_fns:
        exact_hits = by_exact_name.get(fn_name.lower(), [])
        if exact_hits:
            best = exact_hits[0]
            key = (rel_file, fn_name, f"{best.rel_file}:{best.line}")
            if key not in seen_pairs:
                seen_pairs.add(key)
                suggestions.append(
                    f"{rel_file}: newly added `fn {fn_name}` matches existing primitive "
                    f"`{best.name}` at {best.rel_file}:{best.line} ({best.signature}); consider reusing it"
                )
            continue

        added_words = _name_words(fn_name)
        added_types = set(_normalize_type_tokens(sig))
        best_score = 0
        best_match: SymbolEntry | None = None
        for sym, sym_words, sym_types in prim_meta:
            shared_words = added_words & sym_words
            if not shared_words:
                continue
            shared_types = added_types & sym_types
            score = len(shared_words) * 3 + len(shared_types)
            if len(shared_words) >= 2 or (len(shared_words) >= 1 and len(shared_types) >= 2):
                if score > best_score:
                    best_score = score
                    best_match = sym

        if best_match is not None:
            key = (rel_file, fn_name, f"{best_match.rel_file}:{best_match.line}")
            if key not in seen_pairs:
                seen_pairs.add(key)
                suggestions.append(
                    f"{rel_file}: newly added `fn {fn_name}` resembles existing primitive "
                    f"`{best_match.name}` at {best_match.rel_file}:{best_match.line} ({best_match.signature}); consider reusing it"
                )

    return suggestions


def resolve_crate(records: list[CrateRecord], query: str) -> CrateRecord | None:
    """Resolve a crate by ``crates/<slug>``, ``<slug>``, or Cargo package name."""
    norm = query.strip().replace("\\", "/").rstrip("/")
    for rec in records:
        if norm in (rec.rel_dir, rec.rel_dir.removeprefix("crates/"), rec.package):
            return rec
    return None


def render_crate_index(root: Path) -> str:
    """Render deterministic ``docs/CRATE_INDEX.md`` for human browsing on GitHub."""
    records, excluded = load_crate_records(root)
    by_layer: dict[str, list[CrateRecord]] = {}
    for rec in records:
        by_layer.setdefault(rec.layer_id, []).append(rec)

    lines: list[str] = [
        "# Workspace Crate Index",
        "",
        "Auto-generated human directory of every active and vendored crate in Irori's Cargo workspace.",
        "For architecture rules and macro layers see [docs/ARCHITECTURE.md](ARCHITECTURE.md).",
        "AI agents should query `.github/scripts/catalog.py` instead of loading this full index.",
        "",
        "Regenerate with `python3 .github/scripts/catalog.py --write-index`.",
        "",
        f"Active workspace crates: {len(records)}. Excluded vendored crates: {len(excluded)}.",
        "",
    ]

    for label, layer_id in LAYER_ORDER:
        group = sorted(by_layer.get(layer_id, []), key=lambda r: r.rel_dir)
        if not group:
            continue
        lines.append(f"## {label}")
        lines.append("")
        lines.append("| Directory | Package | Fan-In | Fan-Out | Overview |")
        lines.append("| --- | --- | --- | --- | --- |")
        for rec in group:
            lines.append(
                f"| `{rec.rel_dir}` | `{rec.package}` | {len(rec.fan_in)} | {len(rec.fan_out)} | {rec.summary} |"
            )
        lines.append("")

    unassigned = sorted(by_layer.get("unassigned", []), key=lambda r: r.rel_dir)
    if unassigned:
        lines.append("## Unassigned Crates")
        lines.append("")
        lines.append("| Directory | Package | Fan-In | Fan-Out | Overview |")
        lines.append("| --- | --- | --- | --- | --- |")
        for rec in unassigned:
            lines.append(
                f"| `{rec.rel_dir}` | `{rec.package}` | {len(rec.fan_in)} | {len(rec.fan_out)} | {rec.summary} |"
            )
        lines.append("")

    if excluded:
        lines.append("## Excluded Vendored Crates")
        lines.append("")
        lines.append("Listed in `[workspace].exclude` in root `Cargo.toml`:")
        lines.append("")
        lines.append("| Path | Package | Purpose |")
        lines.append("| --- | --- | --- |")
        for ex_rel, ex_pkg, desc in excluded:
            lines.append(f"| `{ex_rel}` | `{ex_pkg}` | {desc} |")
        lines.append("")

    return "\n".join(lines).rstrip() + "\n"


def check_crate_index(root: Path) -> list[str]:
    """Return problems if ``docs/CRATE_INDEX.md`` is missing or out of sync."""
    index_path = root / CRATE_INDEX_REL
    if not index_path.is_file():
        return [
            f"{CRATE_INDEX_REL}: missing generated crate index; run `python3 .github/scripts/catalog.py --write-index`"
        ]
    expected = render_crate_index(root)
    actual = index_path.read_text(encoding="utf-8").replace("\r\n", "\n")
    if actual != expected:
        return [
            f"{CRATE_INDEX_REL}: out of sync with Cargo.toml and crate `//!` docs; run `python3 .github/scripts/catalog.py --write-index`"
        ]
    return []


def dump_catalog_json(root: Path, out_path: Path) -> None:
    """Write compact JSON catalog of crates and shared primitives to ``out_path``."""
    records, excluded = load_crate_records(root)
    primitive_crates = (
        LAYER_FILTER_GROUPS["core"]
        | LAYER_FILTER_GROUPS["ui"]
        | LAYER_FILTER_GROUPS["services"]
    )
    symbols = index_public_symbols(root, crate_filter=primitive_crates)
    payload = {
        "crates": [
            {
                "dir": r.rel_dir,
                "package": r.package,
                "layer": r.layer_id,
                "summary": r.summary,
                "prod_lines": r.prod_lines,
                "fan_in": len(r.fan_in),
                "fan_out": len(r.fan_out),
                "workspace_deps": list(r.fan_out),
                "pub_fn_count": r.pub_fn_count,
                "pub_api_count": r.pub_api_count,
            }
            for r in records
        ],
        "excluded": [
            {"dir": ex_rel, "package": ex_pkg, "purpose": desc}
            for ex_rel, ex_pkg, desc in excluded
        ],
        "primitives": [
            {
                "file": s.rel_file,
                "line": s.line,
                "crate": s.crate_dir,
                "kind": s.kind,
                "name": s.name,
                "signature": s.signature,
                "doc": s.doc,
            }
            for s in symbols
        ],
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8", newline="\n")


def _load_json_dict(path: Path) -> dict:
    if not path.is_file():
        return {}
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except (OSError, json.JSONDecodeError):
        return {}


def format_hubs_report(root: Path) -> str:
    """Render Hub metrics vs budgets and leaf crates approaching 25k LOC."""
    records, _ = load_crate_records(root)
    by_rel = {r.rel_dir: r for r in records}
    coupling = _load_json_dict(root / ".github/scripts/hub_coupling_baseline.json")
    loc_base = _load_json_dict(root / arch.CRATE_LOC_BASELINE_REL)
    svc_api = _load_json_dict(root / arch.SERVICES_API_BASELINE_REL)
    hub_api = _load_json_dict(root / ".github/scripts/hub_api_baseline.json")

    lines = [
        "Hubs Summary:",
        f"{'Crate':<22} {'Fan-In':>10} {'Fan-Out':>10} {'pub fn':>10} {'pub API':>11} {'ProdLOC':>12}",
        "-" * 81,
    ]
    fan_in_limits = coupling.get("fan_in", {}) if isinstance(coupling.get("fan_in"), dict) else {}
    fan_out_limits = coupling.get("fan_out", {}) if isinstance(coupling.get("fan_out"), dict) else {}
    for rel in HUB_CRATES:
        rec = by_rel.get(rel)
        if rec is None:
            continue
        fi_lim = fan_in_limits.get(rel)
        fo_lim = fan_out_limits.get(rel)
        svc_lim = svc_api.get(rel)
        hub_lim = hub_api.get(rel)
        loc_lim = loc_base.get(rel, arch.CRATE_LOC_CEILING)
        fi_str = f"{len(rec.fan_in)}/{fi_lim}" if fi_lim is not None else str(len(rec.fan_in))
        fo_str = f"{len(rec.fan_out)}/{fo_lim}" if fo_lim is not None else str(len(rec.fan_out))
        fn_str = f"{rec.pub_fn_count}/{svc_lim}" if svc_lim is not None else str(rec.pub_fn_count)
        api_str = f"{rec.pub_api_count}/{hub_lim}" if hub_lim is not None else str(rec.pub_api_count)
        loc_str = f"{rec.prod_lines}/{loc_lim}"
        lines.append(f"{rel:<22} {fi_str:>10} {fo_str:>10} {fn_str:>10} {api_str:>11} {loc_str:>12}")

    near_ceiling = [
        r
        for r in records
        if r.rel_dir not in HUB_CRATES and r.prod_lines >= LEAF_WARN_LOC
    ]
    near_ceiling.sort(key=lambda r: -r.prod_lines)
    lines.append("")
    lines.append(f"Leaf Crates >= {LEAF_WARN_LOC} ProdLOC (ceiling {arch.CRATE_LOC_CEILING}):")
    if not near_ceiling:
        lines.append("  (none)")
    else:
        for rec in near_ceiling:
            lim = loc_base.get(rec.rel_dir, arch.CRATE_LOC_CEILING)
            lines.append(
                f"  {rec.rel_dir:<28} {rec.prod_lines:>6} / {lim:<6}  "
                f"(fan-in {len(rec.fan_in)}, fan-out {len(rec.fan_out)})"
            )
    return "\n".join(lines)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[2],
        help="Repository root directory.",
    )
    parser.add_argument(
        "--write-index",
        action="store_true",
        help=f"Generate {CRATE_INDEX_REL} from Cargo.toml and crate //! docs.",
    )
    parser.add_argument(
        "--check-index",
        action="store_true",
        help=f"Verify {CRATE_INDEX_REL} is up to date.",
    )
    parser.add_argument(
        "--dump-json",
        type=Path,
        default=None,
        help="Export compact JSON catalog to the given path.",
    )
    sub = parser.add_subparsers(dest="command")

    p_search = sub.add_parser("search", help="Search public primitives across workspace layers.")
    p_search.add_argument("term", help="Search substring (case-insensitive).")
    p_search.add_argument(
        "--layer",
        choices=("core", "ui", "services", "all"),
        default="all",
        help="Restrict search to a workspace layer.",
    )
    p_search.add_argument("--limit", type=int, default=40, help="Maximum results to print.")

    p_suggest = sub.add_parser(
        "suggest-diff",
        help="Suggest existing core/ui primitives for newly added functions in feature/store diffs.",
    )
    p_suggest.add_argument("--base", default=None, help="Base git revision or SHA.")
    p_suggest.add_argument("--head", default=None, help="Head git revision or SHA.")

    p_crate = sub.add_parser("crate", help="Show details for a single workspace crate.")
    p_crate.add_argument("name", help="Crate directory, folder slug, or Cargo package name.")

    sub.add_parser("hubs", help="Show Hub coupling/API/LOC budgets and large leaf crates.")

    args = parser.parse_args(argv)
    root = args.root.resolve()

    if args.write_index:
        content = render_crate_index(root)
        target = root / CRATE_INDEX_REL
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content, encoding="utf-8", newline="\n")
        print(f"Wrote {CRATE_INDEX_REL}")
        return 0

    if args.check_index:
        problems = check_crate_index(root)
        prefix = "::error::" if os.environ.get("GITHUB_ACTIONS") else "error: "
        for problem in problems:
            print(f"{prefix}{problem}")
        if not problems:
            print(f"OK: {CRATE_INDEX_REL} is up to date")
            return 0
        return 1

    if args.dump_json is not None:
        dump_catalog_json(root, args.dump_json.resolve())
        print(f"Wrote catalog JSON to {args.dump_json}")
        return 0

    if args.command == "search":
        matches = search_symbols(root, args.term, layer=args.layer, limit=args.limit)
        if not matches:
            print(f"No matches found for '{args.term}' (layer={args.layer}).")
            return 0
        for sym in matches:
            doc_part = f"  // {sym.doc}" if sym.doc else ""
            print(f"{sym.rel_file}:{sym.line}  {sym.signature}{doc_part}")
        return 0

    if args.command == "suggest-diff":
        suggestions = suggest_reuse_for_diff(root, base_sha=args.base, head_sha=args.head)
        prefix = "::notice::" if os.environ.get("GITHUB_ACTIONS") else "notice: "
        for msg in suggestions:
            print(f"{prefix}{msg}")
        if not suggestions:
            print("OK: no reuse suggestions for current diff")
        return 0

    if args.command == "crate":
        records, _ = load_crate_records(root)
        rec = resolve_crate(records, args.name)
        if rec is None:
            print(f"error: unknown active workspace crate '{args.name}'", file=sys.stderr)
            return 1
        print(f"Crate:    {rec.rel_dir} ({rec.package})")
        print(f"Layer:    {rec.layer_label}")
        print(f"Overview: {rec.summary}")
        print(f"ProdLOC:  {rec.prod_lines}  (pub fn: {rec.pub_fn_count}, pub API: {rec.pub_api_count})")
        print(f"Fan-In:   {len(rec.fan_in)} ({', '.join(rec.fan_in) or 'none'})")
        print(f"Fan-Out:  {len(rec.fan_out)} ({', '.join(rec.fan_out) or 'none'})")
        return 0

    if args.command == "hubs":
        print(format_hubs_report(root))
        return 0

    parser.print_help()
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
