#!/usr/bin/env python3
"""Validate Irori's canonical agent rulebook, thin pointers, Mermaid graphs, and code paths.

Runs automatically in CI through ``.github/workflows/pr-rules.yml`` (via
``test_check_agent_docs.py``) and locally from the repository root:

    python3 .github/scripts/check_agent_docs.py

Checks performed:
1. Context-window size and line budgets on ``AGENTS.md`` (<= 12,000 bytes,
   <= 120 lines) and thin regular-file pointer invariants on ``CLAUDE.md``
   (requiring ``@AGENTS.md``) and ``.github/copilot-instructions.md`` (not
   symlinks, <= 600 bytes, 2 to 3 lines, referencing ``AGENTS.md``).
2. Relative Markdown links and ``#heading-anchor`` fragments across all
   normative and repository README docs, plus prose hygiene (zero em/en dashes
   or ``- **Label:**`` bold list headers in normative docs, repository READMEs,
   and ``.github/ISSUE_TEMPLATE/*.yml``, zero recreated bloat docs such as
   ``DESIGN.md``, ``MAINTAINERS.md``, or unapproved ``docs/**/*.md``, and no
   lowercase ``.github/pull_request_template.md`` case collision).
3. Explicit repository code paths in inline code and fenced blocks
   (``crates/...``, ``packaging/...``, ``.github/...``, ``assets/...``,
   ``docs/...``, ``website/...``, ``tests/...``, ``fuzz/...``,
   ``<package>/src/...`` aliases, and ``<subdir>/<file>.rs`` module paths).
4. Bidirectional active and excluded workspace crate parity and compile-time
   ``Cargo.toml`` dependency edge parity between root ``Cargo.toml``, the crate
   tables in ``docs/ARCHITECTURE.md``, and Graph 1 in ``docs/ARCHITECTURE.md``.
5. Mermaid diagram headers, balanced ``subgraph``/sequence blocks, quoted
   parentheses in bracketed and rounded node labels, unescaped ``#`` entity
   hazards, and raw ``<tag>`` substrings stripped by GitHub's DOMPurify HTML
   label sanitizer.
6. The 800-line ceiling on new production ``*.rs`` modules and legacy ratchet
   in ``.github/scripts/large_rs_baseline.json``, plus ``//!`` module docs on
   every first-party active crate entrypoint (``crates/*/src/{lib,main}.rs``).
7. Manifest parity between root ``Cargo.toml`` and isolated ``fuzz/Cargo.toml``
   (edition, exact ``gpui-kit = "=<ver>"`` pin, ``[patch.crates-io]`` ``gpui-*``
   paths, and ``[[bin]]`` coverage of ``fuzz/fuzz_targets/*.rs``).
8. Bidirectional ``Route`` enum parity between ``crates/ui/src/nav.rs`` and
   ``docs/FEATURE_MAP.md``, plus structured ``.agents/skills/<slug>/SKILL.md``
   validation (YAML frontmatter, indexing in ``AGENTS.md``, size budget, links,
   code paths, and prose hygiene).
"""

from __future__ import annotations

import argparse
import glob
import json
import os
from pathlib import Path
import re
import sys
import tomllib

AGENTS_MAX_BYTES = 12_000
AGENTS_MAX_LINES = 120
SKILL_MAX_BYTES = 20_000
POINTER_MAX_BYTES = 600
POINTER_MIN_LINES = 2
POINTER_MAX_LINES = 3
DOCS_MAX_BYTES = 55_000
ARCH_MAX_BYTES = 20_000
GENERATED_INDEX_MAX_BYTES = 120_000
CRATE_INDEX_REL = "docs/CRATE_INDEX.md"
LARGE_RS_CEILING = 800
LARGE_RS_BASELINE_REL = ".github/scripts/large_rs_baseline.json"
MIN_ARCH_MERMAID_BLOCKS = 2

THIN_POINTER_DOCS = (
    "CLAUDE.md",
    ".github/copilot-instructions.md",
)

REQUIRED_DOCS = (
    "AGENTS.md",
    "CLAUDE.md",
    ".github/copilot-instructions.md",
    ".github/PULL_REQUEST_TEMPLATE.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "THIRD-PARTY-NOTICES.md",
    "docs/ARCHITECTURE.md",
    "docs/EXTENSIONS.md",
    "docs/FEATURE_MAP.md",
    "docs/RELEASING.md",
    "docs/BENCHMARKS.md",
    "docs/UI_REVAMP.md",
)

NORMATIVE_PATH_DOCS = (
    "AGENTS.md",
    "CLAUDE.md",
    ".github/copilot-instructions.md",
    ".github/PULL_REQUEST_TEMPLATE.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "THIRD-PARTY-NOTICES.md",
    "docs/ARCHITECTURE.md",
    "docs/EXTENSIONS.md",
    "docs/FEATURE_MAP.md",
    "docs/RELEASING.md",
    "docs/BENCHMARKS.md",
    "docs/UI_REVAMP.md",
)

OPTIONAL_NORMATIVE_DOCS = (
    "fuzz/README.md",
    "tests/postman/README.md",
)

OPTIONAL_LINK_DOCS = (
    "README.md",
    "website/README.md",
    "docs/THEMES.md",
    "docs/THEMES.pt-BR.md",
    *OPTIONAL_NORMATIVE_DOCS,
)

APPROVED_DOCS_MD = frozenset({
    "docs/ARCHITECTURE.md",
    "docs/CRATE_INDEX.md",
    "docs/EXTENSIONS.md",
    "docs/FEATURE_MAP.md",
    "docs/RELEASING.md",
    "docs/BENCHMARKS.md",
    "docs/THEMES.md",
    "docs/THEMES.pt-BR.md",
    "docs/UI_REVAMP.md",
})

APPROVED_ADR_RE = re.compile(r"^docs/adr/[0-9]{4}-[a-z0-9]+(?:-[a-z0-9]+)*\.md$")

DISALLOWED_BLOAT_DOCS = (
    "DESIGN.md",
    "MAINTAINERS.md",
    "tests/postman/simulations/runtime-releases.context.md",
)

# Build-time generated files documented in release/QA prose that are not tracked in Git.
GENERATED_REPO_PATHS = frozenset({
    "packaging/flatpak/cargo-sources.json",
})

REPO_PATH_PREFIXES = (
    "crates/",
    "packaging/",
    ".github/",
    ".agents/",
    "assets/",
    "docs/",
    "website/",
    "tests/",
    "fuzz/",
)

CRATE_SUBPATH_ROOTS = {
    "src",
    "locales",
    "tests",
    "benches",
    "examples",
    "Cargo.toml",
    "README.md",
    "PATCHES.md",
    "build.rs",
}

FENCE_OPEN_RE = re.compile(r"^ {0,3}(`{3,}|~{3,})([^\n]*)$")
ATX_HEADING_RE = re.compile(r"^ {0,3}#{1,6}[ \t]+(.+?)(?:[ \t]+#+[ \t]*)?$")
FLOWCHART_HEADER_RE = re.compile(r"^(?:flowchart|graph)\s+(?:TD|TB|BT|RL|LR)\b")
OTHER_MERMAID_HEADER_RE = re.compile(
    r"^(?:sequenceDiagram|stateDiagram(?:-v2)?|classDiagram|erDiagram)\b"
)
SEQUENCE_BLOCK_OPEN_RE = re.compile(
    r"^(?:loop|alt|opt|par|critical|break|rect|box)\b"
)
TEMPLATE_MARKERS_RE = re.compile(r"[*<>\{\}\$\(\?]")
BRACE_GROUP_RE = re.compile(r"\{([a-zA-Z0-9_.,-]+)\}")
FENCED_REPO_PATH_RE = re.compile(
    r"(?<![a-zA-Z0-9_/:.-])(?:crates|packaging|\.github|\.agents|assets|docs|website|tests|fuzz)/[a-zA-Z0-9_<>/.*{},-]+(?:\.[a-zA-Z0-9_]+)?"
)
BOLD_INLINE_LIST_HEADER_RE = re.compile(
    r'^\s*[-*+]\s+["\']?(?:\*\*[^*\n]+:\*\*|\*\*[^*\n]+\*\*:)'
)
RELATIVE_RS_SUBPATH_RE = re.compile(r"^[a-zA-Z0-9_-]+(?:/[a-zA-Z0-9_-]+)+\.rs$")
ARCH_CRATE_TABLE_ROW_RE = re.compile(
    r"^\|\s*`(crates/[a-zA-Z0-9_-]+)`\s*\|\s*`([a-zA-Z0-9_-]+)`\s*\|"
)
MERMAID_RAW_HTML_TAG_RE = re.compile(r"<(?!br\s*/?>)[a-zA-Z/][^>]*>")
MERMAID_BAD_HASH_RE = re.compile(r"#(?!(?:quot|amp|lt|gt|[0-9]+);)")
YAML_BLOCK_SCALAR_HEADER_RE = re.compile(r":\s*[|>][+-]?[0-9]*\s*(?:#.*)?$")
GRAPH_SUBGRAPH_RE = re.compile(r"^subgraph\s+([A-Za-z0-9_]+)\b")
GRAPH_NODE_DEF_RE = re.compile(
    r'^([A-Za-z0-9_]+)\["([^\(\"]+)\s*\(\s*(crates/[a-zA-Z0-9_-]+)\s*\)"\]$'
)
GRAPH_SOLID_ARROW_RE = re.compile(
    r'^([A-Za-z0-9_]+)\s+-(?:-\s*"[^"]*"\s*-)?->\s+([A-Za-z0-9_]+)$'
)
GRAPH_DOTTED_ARROW_RE = re.compile(
    r'^([A-Za-z0-9_]+)\s+-\.(?:\s*"[^"]*"\s*\.)?->\s+([A-Za-z0-9_]+)$'
)
SECURITY_FORBID_CRATE_RE = re.compile(r"^\s*[-*+]\s+`(crates/[a-zA-Z0-9_-]+)`(?:\s|$)")


def _collect_manifest_dep_names(table: object, out: set[str]) -> None:
    if not isinstance(table, dict):
        return
    for dep_key, dep_val in table.items():
        if isinstance(dep_val, dict) and isinstance(dep_val.get("package"), str):
            out.add(dep_val["package"])
        else:
            out.add(str(dep_key))


class WorkspaceInfo:
    """Active workspace members, excluded crates, package aliases, Cargo edges, and `.rs` suffix index."""

    def __init__(
        self,
        active_members: list[tuple[str, str]],
        alias_to_dir: dict[str, str],
        all_crate_pkgs: dict[str, str],
        rs_suffixes: set[str],
        excluded_dirs: set[str] | None = None,
        cargo_edges: set[tuple[str, str]] | None = None,
        forbid_unsafe_dirs: set[str] | None = None,
    ) -> None:
        self.active_members = active_members
        self.alias_to_dir = alias_to_dir
        self.all_crate_pkgs = all_crate_pkgs
        self.rs_suffixes = rs_suffixes
        self.excluded_dirs = excluded_dirs or set()
        self.cargo_edges = cargo_edges or set()
        self.forbid_unsafe_dirs = forbid_unsafe_dirs or set()


def _index_crate_rs_suffixes(crate_dir: Path, suffixes: set[str]) -> None:
    src_dir = crate_dir / "src"
    if not src_dir.is_dir():
        return
    for rs_file in src_dir.rglob("*.rs"):
        rel_parts = rs_file.relative_to(crate_dir).parts
        for start_idx in range(len(rel_parts) - 1):
            suffixes.add("/".join(rel_parts[start_idx:]))


def load_workspace_info(root: Path, problems: list[str]) -> WorkspaceInfo:
    cargo_path = root / "Cargo.toml"
    if not cargo_path.is_file():
        problems.append("Cargo.toml: missing workspace root manifest")
        return WorkspaceInfo([], {}, {}, set())

    try:
        manifest = tomllib.loads(cargo_path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        problems.append(f"Cargo.toml: failed to parse TOML ({exc})")
        return WorkspaceInfo([], {}, {}, set())

    workspace = manifest.get("workspace", {})
    ws_unsafe_level = (
        workspace["lints"]["rust"].get("unsafe_code")
        if isinstance(workspace.get("lints"), dict)
        and isinstance(workspace["lints"].get("rust"), dict)
        else None
    )
    ws_forbids_unsafe = ws_unsafe_level in ("forbid", "deny")
    member_patterns = workspace.get("members", [])
    excluded = {Path(p).as_posix().rstrip("/") for p in workspace.get("exclude", [])}

    member_dirs: set[Path] = set()
    for pattern in member_patterns:
        for match_str in glob.glob(str(root / pattern)):
            match_path = Path(match_str)
            if match_path.is_dir() and (match_path / "Cargo.toml").is_file():
                member_dirs.add(match_path)

    active_members: list[tuple[str, str]] = []
    alias_to_dir: dict[str, str] = {}
    all_crate_pkgs: dict[str, str] = {}
    rs_suffixes: set[str] = set()
    raw_compile_deps: dict[str, set[str]] = {}
    forbid_unsafe_dirs: set[str] = set()

    # Map both active and excluded crates under crates/ so `<pkg>/src/...` aliases resolve cleanly.
    crates_dir = root / "crates"
    all_crate_dirs = set(member_dirs)
    if crates_dir.is_dir():
        for child in crates_dir.iterdir():
            if child.is_dir() and (child / "Cargo.toml").is_file():
                all_crate_dirs.add(child)

    for crate_dir in sorted(all_crate_dirs):
        rel = crate_dir.relative_to(root).as_posix()
        alias_to_dir[crate_dir.name] = rel
        _index_crate_rs_suffixes(crate_dir, rs_suffixes)
        try:
            crate_toml = tomllib.loads(
                (crate_dir / "Cargo.toml").read_text(encoding="utf-8")
            )
        except (OSError, tomllib.TOMLDecodeError) as exc:
            problems.append(f"{rel}/Cargo.toml: failed to parse TOML ({exc})")
            continue

        pkg_name = crate_toml.get("package", {}).get("name")
        if not isinstance(pkg_name, str) or not pkg_name:
            problems.append(f"{rel}/Cargo.toml: missing [package].name")
            continue

        alias_to_dir[pkg_name] = rel
        all_crate_pkgs[rel] = pkg_name
        if crate_dir in member_dirs and rel not in excluded:
            active_members.append((rel, pkg_name))
            deps: set[str] = set()
            _collect_manifest_dep_names(crate_toml.get("dependencies"), deps)
            _collect_manifest_dep_names(crate_toml.get("build-dependencies"), deps)
            targets_tbl = crate_toml.get("target")
            if isinstance(targets_tbl, dict):
                for target_cfg in targets_tbl.values():
                    if isinstance(target_cfg, dict):
                        _collect_manifest_dep_names(target_cfg.get("dependencies"), deps)
                        _collect_manifest_dep_names(target_cfg.get("build-dependencies"), deps)
            raw_compile_deps[pkg_name] = deps
            crate_lints = crate_toml.get("lints")
            if isinstance(crate_lints, dict):
                inherits_ws = crate_lints.get("workspace") is True and ws_forbids_unsafe
                explicit_forbid = (
                    isinstance(crate_lints.get("rust"), dict)
                    and crate_lints["rust"].get("unsafe_code") == "forbid"
                )
                if explicit_forbid:
                    forbid_unsafe_dirs.add(rel)
                elif inherits_ws:
                    has_override = False
                    if ws_unsafe_level == "deny":
                        src_dir = crate_dir / "src"
                        if src_dir.is_dir():
                            for rs_file in src_dir.rglob("*.rs"):
                                try:
                                    rs_text = rs_file.read_text(encoding="utf-8")
                                except OSError:
                                    continue
                                if re.search(
                                    r"#!?\[[^\]]*(?:allow|expect)\(\s*unsafe_code\b",
                                    rs_text,
                                ):
                                    has_override = True
                                    break
                    if not has_override:
                        forbid_unsafe_dirs.add(rel)
            if ws_unsafe_level == "deny" and (
                not isinstance(crate_lints, dict) or crate_lints.get("workspace") is not True
            ):
                problems.append(
                    f"{rel}/Cargo.toml: active workspace crate must inherit `[lints] workspace = true` when root Cargo.toml sets unsafe_code = \"deny\""
                )

    if not active_members:
        problems.append("Cargo.toml: no active workspace crates discovered")

    active_pkgs = {pkg for _, pkg in active_members}
    cargo_edges: set[tuple[str, str]] = set()
    for consumer_pkg, deps in raw_compile_deps.items():
        for dep_pkg in deps & active_pkgs:
            if dep_pkg != consumer_pkg:
                cargo_edges.add((dep_pkg, consumer_pkg))

    return WorkspaceInfo(
        active_members,
        alias_to_dir,
        all_crate_pkgs,
        rs_suffixes,
        excluded,
        cargo_edges,
        forbid_unsafe_dirs,
    )


def _strip_frontmatter_lines(lines: list[str]) -> int:
    """Return 0-based line index where body starts after optional YAML frontmatter."""
    if not lines or lines[0].strip() != "---":
        return 0
    for idx in range(1, len(lines)):
        if lines[idx].strip() == "---":
            return idx + 1
    return 0


def iter_markdown_structure(
    text: str,
    rel_doc: str | None = None,
    problems: list[str] | None = None,
) -> tuple[list[tuple[int, str]], list[tuple[int, str, list[tuple[int, str]]]]]:
    """Split Markdown into non-fenced lines and fenced blocks."""
    non_fenced: list[tuple[int, str]] = []
    fenced_blocks: list[tuple[int, str, list[tuple[int, str]]]] = []

    in_fence = False
    fence_char = ""
    fence_len = 0
    fence_open_line = 0
    fence_info = ""
    fence_lines: list[tuple[int, str]] = []

    for idx, line in enumerate(text.splitlines(), start=1):
        if not in_fence:
            match = FENCE_OPEN_RE.match(line)
            if match:
                marker = match.group(1)
                info = match.group(2).strip()
                if marker[0] == "`" and "`" in info:
                    non_fenced.append((idx, line))
                    continue
                in_fence = True
                fence_char = marker[0]
                fence_len = len(marker)
                fence_open_line = idx
                fence_info = info.split()[0] if info else ""
                fence_lines = []
            else:
                non_fenced.append((idx, line))
        else:
            stripped = line.lstrip(" ")
            leading_spaces = len(line) - len(stripped)
            if (
                leading_spaces <= 3
                and stripped.startswith(fence_char * fence_len)
                and stripped.rstrip(" \t") == fence_char * len(stripped.rstrip(" \t"))
            ):
                fenced_blocks.append((fence_open_line, fence_info, fence_lines))
                in_fence = False
            else:
                fence_lines.append((idx, line))

    if in_fence and rel_doc is not None and problems is not None:
        problems.append(f"{rel_doc}:{fence_open_line}: unclosed fenced code block")

    return non_fenced, fenced_blocks


def _find_closing_backticks(line: str, start: int, ticks: int) -> int:
    n = len(line)
    pos = start
    while pos < n:
        if line[pos] == "`":
            run = 1
            while pos + run < n and line[pos + run] == "`":
                run += 1
            if run == ticks:
                return pos
            pos += run
        else:
            pos += 1
    return -1


def _normalize_inline_code_span(span: str) -> str:
    if len(span) >= 2 and span.startswith(" ") and span.endswith(" ") and span.strip(" "):
        return span[1:-1]
    return span


def scan_line_spans_and_links(line: str) -> tuple[list[str], list[str]]:
    """Extract inline backtick code spans and Markdown link targets from one line."""
    code_spans: list[str] = []
    links: list[str] = []
    n = len(line)
    i = 0

    while i < n:
        ch = line[i]
        if ch == "\\":
            i += 2
            continue

        if ch == "`":
            ticks = 1
            while i + ticks < n and line[i + ticks] == "`":
                ticks += 1
            end = _find_closing_backticks(line, i + ticks, ticks)
            if end != -1:
                span = _normalize_inline_code_span(line[i + ticks : end])
                code_spans.append(span)
                i = end + ticks
                continue
            i += ticks
            continue

        is_image = ch == "!" and i + 1 < n and line[i + 1] == "["
        if ch == "[" or is_image:
            label_start = i + 2 if is_image else i + 1
            j = label_start
            depth = 1
            inner_spans: list[str] = []
            while j < n and depth > 0:
                if line[j] == "\\":
                    j += 2
                    continue
                if line[j] == "`":
                    ticks = 1
                    while j + ticks < n and line[j + ticks] == "`":
                        ticks += 1
                    end_tick = _find_closing_backticks(line, j + ticks, ticks)
                    if end_tick != -1:
                        inner_spans.append(
                            _normalize_inline_code_span(line[j + ticks : end_tick])
                        )
                        j = end_tick + ticks
                        continue
                    j += ticks
                    continue
                if line[j] == "[":
                    depth += 1
                elif line[j] == "]":
                    depth -= 1
                    if depth == 0:
                        break
                j += 1

            if depth == 0 and j + 1 < n and line[j + 1] == "(":
                code_spans.extend(inner_spans)
                k = j + 2
                paren_depth = 1
                while k < n and paren_depth > 0:
                    if line[k] == "\\":
                        k += 2
                        continue
                    if line[k] == "(":
                        paren_depth += 1
                    elif line[k] == ")":
                        paren_depth -= 1
                        if paren_depth == 0:
                            break
                    k += 1
                if paren_depth == 0:
                    raw_target = line[j + 2 : k].strip()
                    if raw_target.startswith("<") and ">" in raw_target:
                        raw_target = raw_target[1 : raw_target.index(">")]
                    elif " " in raw_target or "\t" in raw_target:
                        raw_target = raw_target.split()[0]
                    links.append(raw_target)
                    i = k + 1
                    continue

        i += 1

    return code_spans, links


def _github_slugify_heading(raw_heading: str) -> str:
    """Approximate GitHub (`github-slugger`) anchor generation for ATX headings."""
    text = re.sub(r"!\[([^\]]*)\]\([^)]*\)", r"\1", raw_heading)
    text = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", text)
    text = text.replace("`", "")
    text = re.sub(r"<[^>]+>", "", text)
    text = text.strip().lower()
    cleaned = "".join(
        ch for ch in text if ch.isalnum() or ch in (" ", "-", "_")
    )
    return cleaned.replace(" ", "-")


def get_markdown_heading_slugs(
    md_path: Path, cache: dict[Path, set[str]]
) -> set[str]:
    resolved = md_path.resolve()
    cached = cache.get(resolved)
    if cached is not None:
        return cached

    slugs: set[str] = set()
    counts: dict[str, int] = {}
    try:
        raw_text = resolved.read_text(encoding="utf-8")
    except OSError:
        cache[resolved] = slugs
        return slugs

    raw_lines = raw_text.splitlines()
    body_start = _strip_frontmatter_lines(raw_lines)
    body_text = "\n".join(raw_lines[body_start:])
    non_fenced, _ = iter_markdown_structure(body_text)

    for _, line in non_fenced:
        match = ATX_HEADING_RE.match(line)
        if not match:
            continue
        base = _github_slugify_heading(match.group(1))
        if not base:
            continue
        seen = counts.get(base, 0)
        counts[base] = seen + 1
        slugs.add(base if seen == 0 else f"{base}-{seen}")

    cache[resolved] = slugs
    return slugs


def check_relative_link(
    root: Path,
    doc_path: Path,
    line_no: int,
    target: str,
    slug_cache: dict[Path, set[str]],
    problems: list[str],
) -> None:
    rel_doc = doc_path.relative_to(root).as_posix()
    if not target:
        problems.append(f"{rel_doc}:{line_no}: empty Markdown link target")
        return

    lower = target.lower()
    if lower.startswith(("http://", "https://", "mailto:")):
        return
    if lower.startswith("file://"):
        problems.append(
            f"{rel_doc}:{line_no}: local file:// link '{target}' is not portable on GitHub; use a relative path"
        )
        return

    if target.startswith("#"):
        anchor = target[1:]
        if not anchor:
            problems.append(f"{rel_doc}:{line_no}: empty anchor '#' in Markdown link")
            return
        slugs = get_markdown_heading_slugs(doc_path, slug_cache)
        if anchor.lower() not in slugs:
            problems.append(
                f"{rel_doc}:{line_no}: broken heading anchor '#{anchor}' in {rel_doc}"
            )
        return

    without_query = target.split("?", 1)[0]
    path_part, has_hash, anchor = without_query.partition("#")
    if not path_part:
        return

    resolved = (doc_path.parent / path_part).resolve()
    root_resolved = root.resolve()
    try:
        resolved.relative_to(root_resolved)
    except ValueError:
        problems.append(
            f"{rel_doc}:{line_no}: link '{target}' escapes repository root"
        )
        return

    if not resolved.exists():
        problems.append(
            f"{rel_doc}:{line_no}: broken relative link '{target}' (resolved to '{resolved.relative_to(root_resolved).as_posix()}')"
        )
        return

    if has_hash:
        if not anchor:
            problems.append(
                f"{rel_doc}:{line_no}: empty '#' anchor in Markdown link '{target}'"
            )
        elif resolved.is_file() and resolved.suffix.lower() == ".md":
            slugs = get_markdown_heading_slugs(resolved, slug_cache)
            if anchor.lower() not in slugs:
                rel_target = resolved.relative_to(root_resolved).as_posix()
                problems.append(
                    f"{rel_doc}:{line_no}: broken heading anchor '#{anchor}' in '{rel_target}'"
                )


def expand_braces(path_str: str) -> list[str]:
    match = BRACE_GROUP_RE.search(path_str)
    if not match:
        return [path_str]
    prefix = path_str[: match.start()]
    suffix = path_str[match.end() :]
    choices = [part for part in match.group(1).split(",") if part]
    if len(choices) <= 1:
        return [path_str]
    expanded: list[str] = []
    for choice in choices:
        expanded.extend(expand_braces(f"{prefix}{choice}{suffix}"))
    return expanded


def _strip_token_punctuation(raw_token: str) -> str:
    token = raw_token.strip().strip("\"'(),;")
    while token.endswith((":", ".")) and not token.endswith(".."):
        token = token[:-1]
    return token


def normalize_candidate_token(
    raw_token: str, workspace: WorkspaceInfo
) -> str | None:
    """Return a repo-relative path candidate if ``raw_token`` names a repo path."""
    token = _strip_token_punctuation(raw_token)
    if not token or token.startswith(("-", "$", "~", "@", "http://", "https://")):
        return None
    if "://" in token:
        return None

    if ".rs::" in token:
        token = token.split("::", 1)[0]
    if "#" in token:
        token = token.split("#", 1)[0]
    token = _strip_token_punctuation(token)

    if token.startswith(REPO_PATH_PREFIXES):
        if re.fullmatch(r"docs/[a-z0-9]+(?:-[a-z0-9]+)*", token):
            return None
        return token

    if re.fullmatch(r"crates/[a-zA-Z0-9_-]+", token):
        return token

    if "/" in token:
        first, rest = token.split("/", 1)
        mapped_dir = workspace.alias_to_dir.get(first)
        if mapped_dir is not None:
            second = rest.split("/", 1)[0]
            if second in CRATE_SUBPATH_ROOTS:
                return f"{mapped_dir}/{rest}"

    return None


def verify_repo_path_candidate(
    root: Path,
    rel_doc: str,
    line_no: int,
    original_span: str,
    candidate: str,
    problems: list[str],
) -> None:
    brace_cleaned = BRACE_GROUP_RE.sub("x", candidate)
    if TEMPLATE_MARKERS_RE.search(brace_cleaned):
        first_special = TEMPLATE_MARKERS_RE.search(candidate)
        assert first_special is not None
        static_prefix = candidate[: first_special.start()]
        if "/" in static_prefix:
            static_dir = static_prefix.rsplit("/", 1)[0]
            if static_dir and not (root / static_dir).is_dir():
                problems.append(
                    f"{rel_doc}:{line_no}: directory '{static_dir}' in template path `{original_span}` does not exist"
                )
        return

    for expanded in expand_braces(candidate):
        wants_dir = expanded.endswith("/")
        clean = expanded.rstrip("/")
        if not clean:
            continue
        if clean in GENERATED_REPO_PATHS:
            parent_dir = (root / clean).parent
            if not parent_dir.is_dir():
                problems.append(
                    f"{rel_doc}:{line_no}: parent directory '{parent_dir.relative_to(root).as_posix()}' for generated path `{expanded}` does not exist"
                )
            continue
        target = root / clean
        if not target.exists():
            problems.append(
                f"{rel_doc}:{line_no}: referenced path `{expanded}` (from `{original_span}`) does not exist"
            )
        elif wants_dir and not target.is_dir():
            problems.append(
                f"{rel_doc}:{line_no}: referenced directory path `{expanded}` is a file, not a directory"
            )


def check_code_span_paths(
    root: Path,
    rel_doc: str,
    line_no: int,
    span: str,
    workspace: WorkspaceInfo,
    problems: list[str],
) -> None:
    stripped = span.strip()
    if not stripped:
        return

    if not any(ch.isspace() for ch in stripped):
        cleaned = _strip_token_punctuation(stripped.split("::", 1)[0])
        if (
            normalize_candidate_token(stripped, workspace) is None
            and RELATIVE_RS_SUBPATH_RE.match(cleaned)
            and cleaned not in workspace.rs_suffixes
        ):
            problems.append(
                f"{rel_doc}:{line_no}: relative Rust module path `{cleaned}` (from `{stripped}`) does not exist under any `crates/*/src/` directory"
            )
            return

    tokens = [stripped] if not any(ch.isspace() for ch in stripped) else stripped.split()
    seen: set[str] = set()
    skip_next = False
    for tok in tokens:
        if skip_next:
            skip_next = False
            continue
        if tok in ("--head", "--base", "-b"):
            skip_next = True
            continue
        candidate = normalize_candidate_token(tok, workspace)
        if candidate is not None and candidate not in seen:
            seen.add(candidate)
            verify_repo_path_candidate(
                root, rel_doc, line_no, stripped, candidate, problems
            )


def _check_quoted_mermaid_text(
    rel_doc: str, line_no: int, label_text: str, problems: list[str]
) -> None:
    if MERMAID_BAD_HASH_RE.search(label_text):
        problems.append(
            f'{rel_doc}:{line_no}: unescaped `#` inside Mermaid label `"{label_text}"` (use `#35;` or reword without `#`)'
        )
    html_match = MERMAID_RAW_HTML_TAG_RE.search(label_text)
    if html_match:
        problems.append(
            f'{rel_doc}:{line_no}: raw angle-bracket tag `{html_match.group(0)}` in Mermaid label `"{label_text}"` is stripped by GitHub\'s DOMPurify sanitizer'
        )


def check_flowchart_labels(
    rel_doc: str, line_no: int, line: str, problems: list[str]
) -> None:
    """Verify node and edge labels in Mermaid flowcharts are balanced and GitHub-safe."""
    code = line.split("%%", 1)[0]
    n = len(code)
    i = 0
    while i < n:
        if code[i] == '"':
            end_q = code.find('"', i + 1)
            if end_q == -1:
                problems.append(
                    f"{rel_doc}:{line_no}: unclosed double quote in Mermaid statement"
                )
                return
            _check_quoted_mermaid_text(rel_doc, line_no, code[i + 1 : end_q], problems)
            i = end_q + 1
            continue

        if code[i] == "[":
            if i + 1 < n and code[i + 1] == '"':
                end_q = code.find('"', i + 2)
                if end_q == -1 or end_q + 1 >= n or code[end_q + 1] != "]":
                    problems.append(
                        f'{rel_doc}:{line_no}: unclosed quoted Mermaid node label `["..."` (expected closing `"]`)'
                    )
                    return
                _check_quoted_mermaid_text(
                    rel_doc, line_no, code[i + 2 : end_q], problems
                )
                i = end_q + 2
                continue

            if i + 2 < n and code[i + 1] in ("(", "[", "/", "\\") and code[i + 2] == '"':
                opener = code[i + 1]
                expected_inner_close = {
                    "(": ")",
                    "[": "]",
                    "/": "/",
                    "\\": "\\",
                }[opener]
                end_q = code.find('"', i + 3)
                if (
                    end_q == -1
                    or end_q + 2 >= n
                    or code[end_q + 1] not in (expected_inner_close, "/", "\\")
                    or code[end_q + 2] != "]"
                ):
                    problems.append(
                        f'{rel_doc}:{line_no}: unclosed composite Mermaid node label starting with `[{opener}"`'
                    )
                    return
                _check_quoted_mermaid_text(
                    rel_doc, line_no, code[i + 3 : end_q], problems
                )
                i = end_q + 3
                continue

            if i + 1 < n and code[i + 1] == "[":
                end_sub = code.find("]]", i + 2)
                if end_sub == -1:
                    problems.append(
                        f"{rel_doc}:{line_no}: unclosed `[[` in Mermaid subroutine node"
                    )
                    return
                inner = code[i + 2 : end_sub]
                if "(" in inner or ")" in inner:
                    problems.append(
                        f'{rel_doc}:{line_no}: unquoted parentheses inside Mermaid label `[[{inner}]]`; wrap in quotes as `[["{inner}"]]`'
                    )
                i = end_sub + 2
                continue

            if i + 1 < n and code[i + 1] == "(":
                end_cyl = code.find(")]", i + 2)
                if end_cyl == -1:
                    problems.append(
                        f"{rel_doc}:{line_no}: unclosed `[(` in Mermaid cylinder node"
                    )
                    return
                inner = code[i + 2 : end_cyl]
                if "(" in inner or ")" in inner:
                    problems.append(
                        f'{rel_doc}:{line_no}: unquoted parentheses inside Mermaid cylinder label `[({inner})]`; wrap in quotes as `[("{inner}")]`'
                    )
                i = end_cyl + 2
                continue

            end_b = code.find("]", i + 1)
            if end_b == -1:
                problems.append(
                    f"{rel_doc}:{line_no}: unclosed `[` in Mermaid node definition"
                )
                return
            content = code[i + 1 : end_b]
            if "(" in content or ")" in content:
                problems.append(
                    f'{rel_doc}:{line_no}: unquoted parentheses inside Mermaid label `[{content}]`; wrap in quotes as `["{content}"]`'
                )
            html_match = MERMAID_RAW_HTML_TAG_RE.search(content)
            if html_match:
                problems.append(
                    f"{rel_doc}:{line_no}: raw angle-bracket tag `{html_match.group(0)}` in Mermaid label `[{content}]` is stripped by GitHub's DOMPurify sanitizer"
                )
            i = end_b + 1
            continue

        if code[i] == "(" and i > 0 and (code[i - 1].isalnum() or code[i - 1] in ("_", "-")):
            if i + 1 < n and code[i + 1] == '"':
                end_q = code.find('"', i + 2)
                if end_q == -1 or end_q + 1 >= n or code[end_q + 1] != ")":
                    problems.append(
                        f'{rel_doc}:{line_no}: unclosed quoted Mermaid rounded node `("..."` (expected `")`)'
                    )
                    return
                _check_quoted_mermaid_text(
                    rel_doc, line_no, code[i + 2 : end_q], problems
                )
                i = end_q + 2
                continue

            if i + 2 < n and code[i + 1] in ("[", "(") and code[i + 2] == '"':
                inner_close = "]" if code[i + 1] == "[" else ")"
                end_q = code.find('"', i + 3)
                if (
                    end_q == -1
                    or end_q + 2 >= n
                    or code[end_q + 1] != inner_close
                    or code[end_q + 2] != ")"
                ):
                    problems.append(
                        f'{rel_doc}:{line_no}: unclosed composite Mermaid node starting with `({code[i + 1]}"`'
                    )
                    return
                _check_quoted_mermaid_text(
                    rel_doc, line_no, code[i + 3 : end_q], problems
                )
                i = end_q + 3
                continue

            if not (i + 1 < n and code[i + 1] in ("[", "(")):
                depth = 1
                k = i + 1
                has_nested_paren = False
                while k < n and depth > 0:
                    if code[k] == "(":
                        has_nested_paren = True
                        depth += 1
                    elif code[k] == ")":
                        depth -= 1
                        if depth == 0:
                            break
                    k += 1
                if depth > 0:
                    problems.append(
                        f"{rel_doc}:{line_no}: unclosed `(` in Mermaid rounded node"
                    )
                    return
                if has_nested_paren:
                    inner = code[i + 1 : k]
                    problems.append(
                        f'{rel_doc}:{line_no}: unquoted parentheses inside Mermaid rounded node `({inner})`; wrap in quotes as `("{inner}")`'
                    )
                i = k + 1
                continue

        i += 1


def check_mermaid_block(
    rel_doc: str,
    open_line: int,
    block_lines: list[tuple[int, str]],
    problems: list[str],
) -> None:
    active = [
        (ln, raw.strip())
        for ln, raw in block_lines
        if raw.strip() and not raw.strip().startswith("%%")
    ]
    if not active:
        problems.append(f"{rel_doc}:{open_line}: empty mermaid code block")
        return

    first_ln, header = active[0]
    is_flowchart = FLOWCHART_HEADER_RE.match(header) is not None
    is_other = OTHER_MERMAID_HEADER_RE.match(header) is not None
    if not is_flowchart and not is_other:
        problems.append(
            f"{rel_doc}:{first_ln}: unsupported or invalid Mermaid diagram header '{header}'"
        )
        return

    is_sequence = header.startswith("sequenceDiagram")
    depth = 0
    keyword_name = "subgraph" if is_flowchart else "sequence block"

    for ln, stmt in active[1:]:
        stmt_no_comment = stmt.split("%%", 1)[0]
        if is_flowchart:
            if re.match(r"^subgraph\b", stmt_no_comment):
                depth += 1
            elif re.match(r"^end\s*$", stmt_no_comment):
                depth -= 1
                if depth < 0:
                    problems.append(
                        f"{rel_doc}:{ln}: unmatched `end` in Mermaid flowchart"
                    )
                    depth = 0
            check_flowchart_labels(rel_doc, ln, stmt_no_comment, problems)
        elif is_sequence:
            if SEQUENCE_BLOCK_OPEN_RE.match(stmt_no_comment):
                depth += 1
            elif re.match(r"^end\s*$", stmt_no_comment):
                depth -= 1
                if depth < 0:
                    problems.append(
                        f"{rel_doc}:{ln}: unmatched `end` in Mermaid sequenceDiagram"
                    )
                    depth = 0
            html_match = MERMAID_RAW_HTML_TAG_RE.search(stmt_no_comment)
            if html_match:
                problems.append(
                    f"{rel_doc}:{ln}: raw angle-bracket tag `{html_match.group(0)}` in Mermaid sequenceDiagram statement"
                )

    if depth != 0:
        problems.append(
            f"{rel_doc}:{open_line}: Mermaid block has {depth} unclosed {keyword_name}(s) (missing `end`)"
        )


def check_fenced_block_paths(
    root: Path,
    rel_doc: str,
    block_lines: list[tuple[int, str]],
    workspace: WorkspaceInfo,
    problems: list[str],
) -> None:
    """Validate explicit repo paths inside fenced blocks (Mermaid, Bash, Rust, Markdown)."""
    for ln, raw in block_lines:
        seen: set[str] = set()
        for match in FENCED_REPO_PATH_RE.finditer(raw):
            candidate = normalize_candidate_token(match.group(0), workspace)
            if candidate is not None and candidate not in seen:
                seen.add(candidate)
                verify_repo_path_candidate(
                    root, rel_doc, ln, match.group(0), candidate, problems
                )


def check_thin_pointers(root: Path, problems: list[str]) -> None:
    """Ensure CLAUDE.md and .github/copilot-instructions.md stay 2-3 line non-symlink pointer files."""
    for rel in THIN_POINTER_DOCS:
        path = root / rel
        if path.is_symlink():
            problems.append(
                f"{rel}: must be a regular file, never a symlink (symlinks break Git checkouts on Windows)"
            )
            continue
        if not path.is_file():
            continue
        size = _lf_byte_size(path)
        if size > POINTER_MAX_BYTES:
            problems.append(
                f"{rel}: {size} bytes exceeds {POINTER_MAX_BYTES}-byte thin-pointer budget; keep rules in AGENTS.md"
            )
        lines = path.read_text(encoding="utf-8").splitlines()
        if len(lines) < POINTER_MIN_LINES or len(lines) > POINTER_MAX_LINES:
            problems.append(
                f"{rel}: {len(lines)} lines outside {POINTER_MIN_LINES}-{POINTER_MAX_LINES} line thin-pointer contract; keep rules in AGENTS.md"
            )
        text = "\n".join(lines)
        if "AGENTS.md" not in text:
            problems.append(f"{rel}: thin pointer must reference `AGENTS.md`")
        if rel == "CLAUDE.md" and "@AGENTS.md" not in [ln.strip() for ln in lines]:
            problems.append("CLAUDE.md: must include `@AGENTS.md` directive")


def check_workspace_crate_coverage(
    root: Path, workspace: WorkspaceInfo, problems: list[str]
) -> None:
    arch_path = root / "docs" / "ARCHITECTURE.md"
    if not arch_path.is_file():
        return

    arch_text = arch_path.read_text(encoding="utf-8")
    arch_non_fenced, arch_fences = iter_markdown_structure(arch_text)
    index_path = root / CRATE_INDEX_REL

    # O(1) architecture mode: full crate parity lives in auto-generated docs/CRATE_INDEX.md
    # while docs/ARCHITECTURE.md stays compact (< 20 KB) with macro-layer diagrams.
    if index_path.is_file():
        arch_size = _lf_byte_size(arch_path)
        if arch_size > ARCH_MAX_BYTES:
            problems.append(
                f"docs/ARCHITECTURE.md: {arch_size} bytes exceeds {ARCH_MAX_BYTES}-byte O(1) architecture budget"
            )
        mermaid_blocks = [
            (open_ln, lines)
            for open_ln, info, lines in arch_fences
            if info == "mermaid"
        ]
        if len(mermaid_blocks) < MIN_ARCH_MERMAID_BLOCKS:
            problems.append(
                f"docs/ARCHITECTURE.md: expected at least {MIN_ARCH_MERMAID_BLOCKS} Mermaid blocks, found {len(mermaid_blocks)}"
            )
        if "CRATE_INDEX.md" not in arch_text:
            problems.append(
                "docs/ARCHITECTURE.md: must link to generated `CRATE_INDEX.md` for human crate discovery"
            )
        if "catalog.py" not in arch_text:
            problems.append(
                "docs/ARCHITECTURE.md: must reference `.github/scripts/catalog.py` for O(1) agent discovery"
            )
        script_dir = str(Path(__file__).resolve().parent)
        if script_dir not in sys.path:
            sys.path.insert(0, script_dir)
        import catalog  # noqa: PLC0415

        problems.extend(catalog.check_crate_index(root))
        return

    active_dirs = {rel_dir for rel_dir, _ in workspace.active_members}
    active_table_pairs: dict[str, tuple[int, str]] = {}
    excluded_table_pairs: dict[str, tuple[int, str]] = {}
    in_excluded_section = False
    saw_excluded_heading = False

    for line_no, line in arch_non_fenced:
        heading_match = ATX_HEADING_RE.match(line)
        if heading_match:
            hashes = line.lstrip(" ").split()[0]
            heading_lower = heading_match.group(1).lower()
            if "excluded" in heading_lower or "patch.crates-io" in heading_lower:
                in_excluded_section = True
                saw_excluded_heading = True
            elif len(hashes) <= 2:
                in_excluded_section = False
            continue

        row_match = ARCH_CRATE_TABLE_ROW_RE.match(line.strip())
        if not row_match:
            continue

        row_dir, row_pkg = row_match.group(1), row_match.group(2)
        target_map = excluded_table_pairs if in_excluded_section else active_table_pairs
        table_label = "excluded crate table" if in_excluded_section else "active crate table"
        if row_dir in target_map:
            problems.append(
                f"docs/ARCHITECTURE.md:{line_no}: duplicate `{row_dir}` row in {table_label}"
            )
        target_map[row_dir] = (line_no, row_pkg)

        expected_pkg = workspace.all_crate_pkgs.get(row_dir)
        if expected_pkg is None:
            problems.append(
                f"docs/ARCHITECTURE.md:{line_no}: {table_label} lists `{row_dir}`, which does not exist in `crates/`"
            )
            continue
        if expected_pkg != row_pkg:
            problems.append(
                f"docs/ARCHITECTURE.md:{line_no}: {table_label} maps `{row_dir}` to `{row_pkg}`, expected `{expected_pkg}`"
            )
        if in_excluded_section:
            if row_dir in active_dirs or row_dir not in workspace.excluded_dirs:
                problems.append(
                    f"docs/ARCHITECTURE.md:{line_no}: excluded crate table lists `{row_dir}`, which is not in `[workspace].exclude`"
                )
        elif row_dir not in active_dirs:
            problems.append(
                f"docs/ARCHITECTURE.md:{line_no}: active crate table lists `{row_dir}`, which is excluded or missing from `[workspace].members`"
            )

    if saw_excluded_heading:
        for ex_dir in sorted(workspace.excluded_dirs):
            if ex_dir.startswith("crates/") and (root / ex_dir / "Cargo.toml").is_file():
                if ex_dir not in excluded_table_pairs:
                    ex_pkg = workspace.all_crate_pkgs.get(ex_dir, ex_dir)
                    problems.append(
                        f"docs/ARCHITECTURE.md: excluded crate `{ex_pkg}` (`{ex_dir}`) is missing from the excluded `[patch.crates-io]` table"
                    )

    mermaid_blocks = [
        (open_ln, lines)
        for open_ln, info, lines in arch_fences
        if info == "mermaid"
    ]
    if len(mermaid_blocks) < MIN_ARCH_MERMAID_BLOCKS:
        problems.append(
            f"docs/ARCHITECTURE.md: expected at least {MIN_ARCH_MERMAID_BLOCKS} Mermaid blocks, found {len(mermaid_blocks)}"
        )
    if not mermaid_blocks:
        return

    graph1_line, graph1_lines = mermaid_blocks[0]
    graph1 = "\n".join(line for _, line in graph1_lines)

    missing_graph_nodes = False
    for rel_dir, pkg_name in workspace.active_members:
        table_entry = active_table_pairs.get(rel_dir)
        if table_entry is None or table_entry[1] != pkg_name:
            problems.append(
                f"docs/ARCHITECTURE.md: active workspace crate `{pkg_name}` (`{rel_dir}`) is missing from the crate map table"
            )

        node_pair_re = re.compile(
            rf"(?<![a-zA-Z0-9_-]){re.escape(pkg_name)}(?![a-zA-Z0-9_-])[^\"\n]*\(\s*{re.escape(rel_dir)}\s*\)"
        )
        if not node_pair_re.search(graph1):
            missing_graph_nodes = True
            problems.append(
                f"docs/ARCHITECTURE.md:{graph1_line}: active workspace crate `{pkg_name}` (`{rel_dir}`) is missing from Graph 1"
            )

    for mentioned_dir in sorted(set(re.findall(r"\bcrates/[a-zA-Z0-9_-]+\b", graph1))):
        if mentioned_dir not in active_dirs:
            missing_graph_nodes = True
            problems.append(
                f"docs/ARCHITECTURE.md:{graph1_line}: `{mentioned_dir}` in Graph 1 is not an active `[workspace]` crate in `Cargo.toml`"
            )

    if missing_graph_nodes:
        return

    subgraph_pkgs: dict[str, set[str]] = {}
    node_to_pkg: dict[str, str] = {}
    sg_stack: list[str] = []
    solid_arrows: list[tuple[int, str, str, str]] = []
    dotted_arrows: list[tuple[int, str, str, str]] = []

    for ln, raw_line in graph1_lines:
        stmt = raw_line.split("%%", 1)[0].strip()
        if not stmt:
            continue
        sg_match = GRAPH_SUBGRAPH_RE.match(stmt)
        if sg_match:
            sg_id = sg_match.group(1)
            sg_stack.append(sg_id)
            subgraph_pkgs.setdefault(sg_id, set())
            continue
        if re.match(r"^end\s*$", stmt):
            if sg_stack:
                sg_stack.pop()
            continue
        node_match = GRAPH_NODE_DEF_RE.match(stmt)
        if node_match:
            node_id, pkg_str = node_match.group(1), node_match.group(2).strip()
            node_to_pkg[node_id] = pkg_str
            for sg_id in sg_stack:
                subgraph_pkgs[sg_id].add(pkg_str)
            continue
        solid_match = GRAPH_SOLID_ARROW_RE.match(stmt)
        if solid_match:
            solid_arrows.append((ln, solid_match.group(1), solid_match.group(2), stmt))
            continue
        dotted_match = GRAPH_DOTTED_ARROW_RE.match(stmt)
        if dotted_match:
            dotted_arrows.append((ln, dotted_match.group(1), dotted_match.group(2), stmt))

    if len(node_to_pkg) != len(workspace.active_members):
        return

    def _resolve_endpoint(ln: int, ident: str) -> set[str]:
        if ident in node_to_pkg:
            return {node_to_pkg[ident]}
        if ident in subgraph_pkgs:
            return set(subgraph_pkgs[ident])
        problems.append(
            f"docs/ARCHITECTURE.md:{ln}: unknown Mermaid node or subgraph identifier `{ident}` in Graph 1"
        )
        return set()

    covered_pairs: set[tuple[str, str]] = set()
    for ln, src_id, dst_id, raw_stmt in solid_arrows:
        srcs = _resolve_endpoint(ln, src_id)
        dsts = _resolve_endpoint(ln, dst_id)
        if not srcs or not dsts:
            continue
        pairs = {(a, b) for a in srcs for b in dsts if a != b}
        if not (pairs & workspace.cargo_edges):
            problems.append(
                f"docs/ARCHITECTURE.md:{ln}: solid arrow `{raw_stmt}` in Graph 1 matches zero compile-time Cargo.toml dependencies"
            )
        covered_pairs |= pairs

    for ln, src_id, dst_id, raw_stmt in dotted_arrows:
        srcs = _resolve_endpoint(ln, src_id)
        dsts = _resolve_endpoint(ln, dst_id)
        if not srcs or not dsts:
            continue
        pairs = {(a, b) for a in srcs for b in dsts if a != b}
        compile_hits = sorted(pairs & workspace.cargo_edges)
        if compile_hits:
            dep_pkg, cons_pkg = compile_hits[0]
            problems.append(
                f"docs/ARCHITECTURE.md:{ln}: dotted arrow `{raw_stmt}` in Graph 1 covers compile-time Cargo.toml dependency `{dep_pkg} -> {cons_pkg}`; use a solid `-->` arrow"
            )

    for dep_pkg, cons_pkg in sorted(workspace.cargo_edges - covered_pairs):
        problems.append(
            f"docs/ARCHITECTURE.md:{graph1_line}: compile-time Cargo.toml dependency `{dep_pkg} -> {cons_pkg}` is missing from Graph 1"
        )


def _lf_byte_size(path: Path) -> int:
    return len(path.read_text(encoding="utf-8").replace("\r\n", "\n").encode("utf-8"))


def is_production_rs_file(rel: str, excluded_dirs: set[str]) -> bool:
    """Return True for active non-test Rust source files under ``crates/``."""
    norm = rel.replace("\\", "/").lstrip("./")
    if not norm.startswith("crates/") or not norm.endswith(".rs"):
        return False
    for ex in excluded_dirs:
        prefix = ex.rstrip("/") + "/"
        if norm.startswith(prefix):
            return False
    parts = norm.split("/")
    name = parts[-1]
    if name in ("tests.rs", "ui_tests.rs") or name.endswith("_tests.rs"):
        return False
    if len(parts) >= 3 and parts[2] in ("tests", "benches", "examples"):
        return False
    return True


def check_security_forbid_unsafe_coverage(
    root: Path,
    workspace: WorkspaceInfo,
    problems: list[str],
) -> None:
    """Ensure SECURITY.md lists every active workspace crate enforcing unsafe_code = 'forbid'."""
    if not workspace.forbid_unsafe_dirs:
        return
    sec_path = root / "SECURITY.md"
    if not sec_path.is_file() or sec_path.is_symlink():
        return

    non_fenced, _ = iter_markdown_structure(sec_path.read_text(encoding="utf-8"))
    in_section = False
    found_section = False
    listed: dict[str, int] = {}
    for line_no, line in non_fenced:
        heading_match = ATX_HEADING_RE.match(line)
        if heading_match:
            level = len(line.lstrip()) - len(line.lstrip().lstrip("#"))
            title = heading_match.group(1).strip().lower()
            if level == 2 and title == "memory safety guarantees":
                in_section = True
                found_section = True
                continue
            if in_section and level <= 2:
                break
        if in_section:
            item_match = SECURITY_FORBID_CRATE_RE.match(line)
            if item_match:
                listed.setdefault(item_match.group(1), line_no)

    if not found_section:
        problems.append(
            "SECURITY.md: missing `## Memory Safety Guarantees` section listing `unsafe_code = \"forbid\"` crates"
        )
        return

    for rel in sorted(workspace.forbid_unsafe_dirs - set(listed)):
        problems.append(
            f"SECURITY.md: active crate `{rel}` enforces `unsafe_code = \"forbid\"` in Cargo.toml but is missing from `## Memory Safety Guarantees`"
        )
    for rel in sorted(set(listed) - workspace.forbid_unsafe_dirs):
        problems.append(
            f"SECURITY.md:{listed[rel]}: `{rel}` in `## Memory Safety Guarantees` does not enforce `unsafe_code = \"forbid\"` in Cargo.toml"
        )


def check_large_rs_ratchet(
    root: Path,
    workspace: WorkspaceInfo,
    problems: list[str],
    ceiling: int = LARGE_RS_CEILING,
) -> None:
    """Enforce the 800-line ceiling on new Rust modules and prevent legacy files from growing."""
    baseline_path = root / LARGE_RS_BASELINE_REL
    if not baseline_path.is_file():
        return
    try:
        raw = json.loads(baseline_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        problems.append(f"{LARGE_RS_BASELINE_REL}: failed to parse JSON ({exc})")
        return
    if not isinstance(raw, dict) or not all(
        isinstance(k, str) and isinstance(v, int) and not isinstance(v, bool)
        for k, v in raw.items()
    ):
        problems.append(
            f"{LARGE_RS_BASELINE_REL}: expected a JSON object mapping path strings to integer line counts"
        )
        return

    baseline: dict[str, int] = raw
    crates_dir = root / "crates"
    seen: dict[str, int] = {}
    if crates_dir.is_dir():
        for rs_file in sorted(crates_dir.rglob("*.rs")):
            rel = rs_file.relative_to(root).as_posix()
            if not is_production_rs_file(rel, workspace.excluded_dirs):
                continue
            line_count = len(rs_file.read_text(encoding="utf-8").splitlines())
            seen[rel] = line_count
            if rel in baseline:
                allowed = baseline[rel]
                if line_count > allowed:
                    problems.append(
                        f"{rel}: {line_count} lines exceeds legacy ratchet baseline {allowed} "
                        f"in {LARGE_RS_BASELINE_REL}; split into a thin facade plus submodules per AGENTS.md"
                    )
            elif line_count > ceiling:
                problems.append(
                    f"{rel}: {line_count} lines exceeds {ceiling}-line ceiling for new Rust modules; "
                    "split into a thin facade plus submodules per AGENTS.md"
                )

    for rel in sorted(baseline):
        if rel not in seen:
            problems.append(
                f"{LARGE_RS_BASELINE_REL}: `{rel}` no longer exists (or is not a production file); remove it to lock in the cleanup"
            )
        elif seen[rel] <= ceiling:
            problems.append(
                f"{LARGE_RS_BASELINE_REL}: `{rel}` is now {seen[rel]} lines (<= {ceiling}); remove it from the baseline to lock in the reduction"
            )


def _has_crate_inner_doc(text: str) -> bool:
    """Return True when a crate root has an inner doc comment (`//!` or `/*!`) before code."""
    in_block_comment = False
    in_inner_attr = False
    attr_bracket_depth = 0
    for raw_line in text.splitlines():
        line = raw_line.strip()
        if not line:
            continue
        if in_block_comment:
            if "*/" in line:
                in_block_comment = False
            continue
        if in_inner_attr:
            attr_bracket_depth += line.count("[") - line.count("]")
            if attr_bracket_depth <= 0:
                in_inner_attr = False
            continue
        if line.startswith("//!") or line.startswith("/*!"):
            return True
        if line.startswith("//"):
            continue
        if line.startswith("/*"):
            if "*/" not in line[2:]:
                in_block_comment = True
            continue
        if line.startswith("#!["):
            attr_bracket_depth = line.count("[") - line.count("]")
            if attr_bracket_depth > 0:
                in_inner_attr = True
            continue
        return False
    return False


def check_crate_entrypoint_docs(
    root: Path,
    workspace: WorkspaceInfo,
    problems: list[str],
) -> None:
    """Require a `//!` crate overview in every first-party active crate entrypoint."""
    for rel_dir, _ in workspace.active_members:
        src_dir = root / rel_dir / "src"
        candidates = [
            path for path in (src_dir / "lib.rs", src_dir / "main.rs") if path.is_file()
        ]
        if not candidates:
            continue
        for entry in candidates:
            rel_entry = entry.relative_to(root).as_posix()
            if not _has_crate_inner_doc(entry.read_text(encoding="utf-8")):
                problems.append(
                    f"{rel_entry}: missing crate-level `//!` overview before the first code item "
                    "(document crate boundaries and invariants)"
                )


def check_issue_template_prose(
    root: Path,
    workspace: WorkspaceInfo,
    slug_cache: dict[Path, set[str]],
    problems: list[str],
) -> None:
    """Validate prose hygiene, links, and explicit repo paths in .github/ISSUE_TEMPLATE/*.yml."""
    issue_tpl_dir = root / ".github" / "ISSUE_TEMPLATE"
    if not issue_tpl_dir.is_dir():
        return

    for yml_path in sorted(issue_tpl_dir.iterdir()):
        if yml_path.suffix.lower() not in (".yml", ".yaml"):
            continue
        rel_yml = yml_path.relative_to(root).as_posix()
        if yml_path.is_symlink():
            problems.append(f"{rel_yml}: issue template must not be a symlink")
            continue
        if not yml_path.is_file():
            continue

        in_fence = False
        fence_char = ""
        fence_len = 0
        block_scalar_indent: int | None = None
        for line_no, line in enumerate(
            yml_path.read_text(encoding="utf-8").splitlines(), start=1
        ):
            stripped = line.lstrip(" ")
            indent = len(line) - len(stripped)
            if not in_fence:
                if block_scalar_indent is not None and stripped and indent <= block_scalar_indent:
                    block_scalar_indent = None

                if block_scalar_indent is None:
                    if not stripped or stripped.startswith("#"):
                        continue
                    if YAML_BLOCK_SCALAR_HEADER_RE.search(stripped):
                        block_scalar_indent = indent
                        continue

                fence_match = FENCE_OPEN_RE.match(stripped)
                if fence_match and not (
                    fence_match.group(1)[0] == "`" and "`" in fence_match.group(2)
                ):
                    in_fence = True
                    fence_char = fence_match.group(1)[0]
                    fence_len = len(fence_match.group(1))
                    continue
                if "\u2014" in line or "\u2013" in line:
                    problems.append(
                        f"{rel_yml}:{line_no}: em/en dashes (`—` / `–`) are disallowed in issue templates; use commas, colons, or parentheses"
                    )
                if BOLD_INLINE_LIST_HEADER_RE.match(line):
                    problems.append(
                        f"{rel_yml}:{line_no}: `- **Label:**` bold inline list headers are disallowed; write direct prose or subheadings"
                    )
                code_spans, links = scan_line_spans_and_links(line)
                for link in links:
                    check_relative_link(root, yml_path, line_no, link, slug_cache, problems)
                for span in code_spans:
                    check_code_span_paths(root, rel_yml, line_no, span, workspace, problems)
            else:
                if (
                    block_scalar_indent is not None
                    and stripped
                    and indent <= block_scalar_indent
                ):
                    in_fence = False
                    block_scalar_indent = None
                    continue
                if stripped.startswith(fence_char * fence_len) and stripped.rstrip(
                    " \t"
                ) == fence_char * len(stripped.rstrip(" \t")):
                    in_fence = False


def _extract_dep_version(spec: object) -> str | None:
    if isinstance(spec, str):
        return spec.strip()
    if isinstance(spec, dict) and isinstance(spec.get("version"), str):
        return spec["version"].strip()
    return None


def check_fuzz_manifest_parity(root: Path, problems: list[str]) -> None:
    """Keep isolated ``fuzz/Cargo.toml`` synchronized with root ``Cargo.toml`` and ``fuzz/fuzz_targets/*.rs``."""
    fuzz_cargo = root / "fuzz" / "Cargo.toml"
    if not fuzz_cargo.is_file():
        return
    root_cargo = root / "Cargo.toml"
    if not root_cargo.is_file():
        return

    try:
        root_manifest = tomllib.loads(root_cargo.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError):
        return
    try:
        fuzz_manifest = tomllib.loads(fuzz_cargo.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        problems.append(f"fuzz/Cargo.toml: failed to parse TOML ({exc})")
        return

    ws_edition = root_manifest.get("workspace", {}).get("package", {}).get("edition")
    fuzz_edition = fuzz_manifest.get("package", {}).get("edition")
    if isinstance(ws_edition, str) and fuzz_edition != ws_edition:
        problems.append(
            f"fuzz/Cargo.toml: [package].edition is {fuzz_edition!r}, expected {ws_edition!r} matching Cargo.toml"
        )

    ws_deps = root_manifest.get("workspace", {}).get("dependencies", {})
    fuzz_deps = fuzz_manifest.get("dependencies", {})
    uses_gpui = isinstance(fuzz_deps, dict) and (
        "irori-ui" in fuzz_deps or "gpui-kit" in fuzz_deps
    )
    root_gpui_kit = _extract_dep_version(ws_deps.get("gpui-kit")) if isinstance(ws_deps, dict) else None
    if root_gpui_kit and uses_gpui:
        bare_ver = root_gpui_kit.lstrip("=").strip()
        expected_pin = f"={bare_ver}"
        actual_pin = _extract_dep_version(fuzz_deps.get("gpui-kit"))
        if actual_pin != expected_pin:
            problems.append(
                f"fuzz/Cargo.toml: [dependencies].gpui-kit is {actual_pin!r}, expected exact pin {expected_pin!r} matching Cargo.toml"
            )

    root_patches = root_manifest.get("patch", {}).get("crates-io", {})
    fuzz_patches = fuzz_manifest.get("patch", {}).get("crates-io", {})
    actual_gpui_patches: dict[str, str | None] = {}
    if isinstance(fuzz_patches, dict):
        for name, cfg in fuzz_patches.items():
            if isinstance(name, str) and name.startswith("gpui-"):
                raw_p = cfg.get("path") if isinstance(cfg, dict) else None
                actual_gpui_patches[name] = (
                    raw_p.strip().replace("\\", "/") if isinstance(raw_p, str) else None
                )

    if uses_gpui:
        expected_gpui_patches: dict[str, str] = {}
        if isinstance(root_patches, dict):
            for name, cfg in root_patches.items():
                if (
                    isinstance(name, str)
                    and name.startswith("gpui-")
                    and isinstance(cfg, dict)
                    and isinstance(cfg.get("path"), str)
                ):
                    clean_rel = cfg["path"].strip().replace("\\", "/").lstrip("./")
                    expected_gpui_patches[name] = f"../{clean_rel}"

        for name, exp_path in sorted(expected_gpui_patches.items()):
            if actual_gpui_patches.get(name) != exp_path:
                problems.append(
                    f"fuzz/Cargo.toml: [patch.crates-io].{name} path is {actual_gpui_patches.get(name)!r}, expected {exp_path!r} mirroring Cargo.toml"
                )
        for extra_name in sorted(set(actual_gpui_patches) - set(expected_gpui_patches)):
            problems.append(
                f"fuzz/Cargo.toml: [patch.crates-io].{extra_name} is not present in root Cargo.toml [patch.crates-io]"
            )
    else:
        for stale_name in sorted(actual_gpui_patches):
            problems.append(
                f"fuzz/Cargo.toml: [patch.crates-io].{stale_name} is stale because fuzz/Cargo.toml does not depend on irori-ui or gpui-kit"
            )

    fuzz_dir = root / "fuzz"
    declared_bin_paths: set[str] = set()
    bins = fuzz_manifest.get("bin", [])
    if isinstance(bins, list):
        for entry in bins:
            if not isinstance(entry, dict):
                continue
            raw_bin_path = entry.get("path")
            bin_name = entry.get("name", "<unnamed>")
            if not isinstance(raw_bin_path, str) or not raw_bin_path.strip():
                problems.append(f"fuzz/Cargo.toml: [[bin]] {bin_name!r} is missing a 'path'")
                continue
            norm_bin = raw_bin_path.strip().replace("\\", "/").lstrip("./")
            declared_bin_paths.add(norm_bin)
            if not (fuzz_dir / norm_bin).is_file():
                problems.append(
                    f"fuzz/Cargo.toml: [[bin]] {bin_name!r} references missing file 'fuzz/{norm_bin}'"
                )

    targets_dir = fuzz_dir / "fuzz_targets"
    if targets_dir.is_dir():
        for rs_file in sorted(targets_dir.glob("*.rs")):
            rel_target = rs_file.relative_to(fuzz_dir).as_posix()
            if rel_target not in declared_bin_paths:
                problems.append(
                    f"fuzz/Cargo.toml: fuzz target 'fuzz/{rel_target}' is not registered as a [[bin]] entry"
                )


ROUTE_VARIANT_RE = re.compile(r"^\s*([A-Z][A-Za-z0-9_]*)\s*(?:\(|{|,)")
ROUTE_REF_RE = re.compile(r"\bRoute::([A-Z][A-Za-z0-9_]*)\b")
SKILL_SLUG_RE = re.compile(r"^[a-z0-9][a-z0-9-]*$")


def _parse_route_variants(nav_text: str) -> set[str]:
    """Extract variant names from ``pub enum Route { ... }`` in ``nav.rs``."""
    match = re.search(r"\bpub\s+enum\s+Route\s*\{", nav_text)
    if not match:
        return set()
    body_start = match.end()
    depth = 1
    pos = body_start
    while pos < len(nav_text) and depth > 0:
        ch = nav_text[pos]
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
        pos += 1
    body = nav_text[body_start : pos - 1]
    variants: set[str] = set()
    in_block_comment = False
    for raw_line in body.splitlines():
        line = raw_line
        if in_block_comment:
            end_idx = line.find("*/")
            if end_idx == -1:
                continue
            line = line[end_idx + 2 :]
            in_block_comment = False
        while "/*" in line:
            start_idx = line.find("/*")
            end_idx = line.find("*/", start_idx + 2)
            if end_idx == -1:
                line = line[:start_idx]
                in_block_comment = True
                break
            line = line[:start_idx] + line[end_idx + 2 :]
        slash_idx = line.find("//")
        if slash_idx != -1:
            line = line[:slash_idx]
        stripped = line.strip()
        if not stripped or stripped.startswith("#["):
            continue
        vm = ROUTE_VARIANT_RE.match(stripped)
        if vm:
            variants.add(vm.group(1))
    return variants


def check_feature_map_routes(root: Path, problems: list[str]) -> None:
    """Verify bidirectional ``Route`` parity between ``crates/ui/src/nav.rs`` and ``docs/FEATURE_MAP.md``."""
    nav_path = root / "crates" / "ui" / "src" / "nav.rs"
    map_path = root / "docs" / "FEATURE_MAP.md"
    if not nav_path.is_file() or not map_path.is_file() or map_path.is_symlink():
        return
    declared = _parse_route_variants(nav_path.read_text(encoding="utf-8"))
    if not declared:
        return
    documented = set(ROUTE_REF_RE.findall(map_path.read_text(encoding="utf-8")))
    for missing in sorted(declared - documented):
        problems.append(
            f"docs/FEATURE_MAP.md: missing Route::{missing} declared in crates/ui/src/nav.rs"
        )
    for stale in sorted(documented - declared):
        problems.append(
            f"docs/FEATURE_MAP.md: documents unknown Route::{stale} not found in crates/ui/src/nav.rs"
        )


def _parse_skill_frontmatter(text: str) -> dict[str, str] | None:
    """Parse minimal ``key: value`` YAML frontmatter delimited by ``---`` lines."""
    lines = text.splitlines()
    if not lines or lines[0].strip() != "---":
        return None
    end_idx = None
    for idx in range(1, len(lines)):
        if lines[idx].strip() == "---":
            end_idx = idx
            break
    if end_idx is None:
        return None
    meta: dict[str, str] = {}
    for line in lines[1:end_idx]:
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if ":" not in stripped:
            continue
        key, val = stripped.split(":", 1)
        meta[key.strip()] = val.strip().strip('"').strip("'")
    return meta


def check_skills(root: Path, problems: list[str]) -> list[Path]:
    """Validate structured on-demand skills under ``.agents/skills/<slug>/SKILL.md``."""
    skills_dir = root / ".agents" / "skills"
    if not skills_dir.exists():
        return []
    agents_path = root / "AGENTS.md"
    agents_text = (
        agents_path.read_text(encoding="utf-8")
        if agents_path.is_file() and not agents_path.is_symlink()
        else ""
    )
    entries = sorted(p for p in skills_dir.rglob("*") if p.is_file() or p.is_symlink())
    if not entries:
        problems.append(".agents/skills: empty legacy skills directory should be removed")
        return []
    valid_skills: list[Path] = []
    for entry in entries:
        rel = entry.relative_to(root).as_posix()
        rel_parts = entry.relative_to(skills_dir).parts
        if entry.is_symlink():
            problems.append(f"{rel}: skill file must be a regular file, never a symlink")
            continue
        if len(rel_parts) != 2 or rel_parts[1] != "SKILL.md" or not SKILL_SLUG_RE.match(rel_parts[0]):
            problems.append(
                f"{rel}: skill files must use '.agents/skills/<kebab-slug>/SKILL.md' layout"
            )
            continue
        slug = rel_parts[0]
        size = _lf_byte_size(entry)
        if size > SKILL_MAX_BYTES:
            problems.append(f"{rel}: {size} bytes exceeds {SKILL_MAX_BYTES}-byte skill budget")
        text = entry.read_text(encoding="utf-8")
        meta = _parse_skill_frontmatter(text)
        if meta is None:
            problems.append(f"{rel}: missing YAML frontmatter delimited by '---'")
        else:
            if meta.get("name") != slug:
                problems.append(
                    f"{rel}: frontmatter 'name' is {meta.get('name')!r}, expected {slug!r}"
                )
            if not meta.get("description"):
                problems.append(f"{rel}: frontmatter 'description' must be non-empty")
        if rel not in agents_text:
            problems.append(f"{rel}: skill must be indexed from AGENTS.md")
        valid_skills.append(entry)
    return valid_skills


def check_repo(root: Path) -> list[str]:
    """Validate ``root`` and return every problem found (empty when clean)."""
    problems: list[str] = []
    slug_cache: dict[Path, set[str]] = {}

    check_thin_pointers(root, problems)

    github_dir = root / ".github"
    if github_dir.is_dir():
        for gh_entry in sorted(os.listdir(github_dir)):
            if (
                gh_entry != "PULL_REQUEST_TEMPLATE.md"
                and gh_entry.lower() == "pull_request_template.md"
            ):
                problems.append(
                    f".github/{gh_entry}: legacy lowercase PR template conflicts with .github/PULL_REQUEST_TEMPLATE.md on case-insensitive filesystems"
                )

    for rel_bloat in DISALLOWED_BLOAT_DOCS:
        bloat_target = Path(rel_bloat)
        parent_dir = root / bloat_target.parent
        if not parent_dir.is_dir():
            continue
        target_lower = bloat_target.name.lower()
        for entry_name in sorted(os.listdir(parent_dir)):
            if entry_name.lower() == target_lower:
                matched_rel = (
                    entry_name
                    if bloat_target.parent == Path(".")
                    else f"{bloat_target.parent.as_posix()}/{entry_name}"
                )
                problems.append(
                    f"{matched_rel}: deleted bloat doc must not be recreated; consolidate rules in AGENTS.md, CONTRIBUTING.md, or tests/postman/README.md"
                )

    for rel in REQUIRED_DOCS:
        path = root / rel
        if path.is_symlink():
            if rel not in THIN_POINTER_DOCS:
                problems.append(f"{rel}: documentation file must not be a symlink")
            continue
        if not path.is_file() or (
            path.parent.is_dir() and path.name not in os.listdir(path.parent)
        ):
            problems.append(f"{rel}: required documentation file is missing")

    agents_path = root / "AGENTS.md"
    if agents_path.is_file() and not agents_path.is_symlink():
        agents_size = _lf_byte_size(agents_path)
        if agents_size > AGENTS_MAX_BYTES:
            problems.append(
                f"AGENTS.md: {agents_size} bytes exceeds {AGENTS_MAX_BYTES}-byte context budget"
            )
        agents_lines = len(agents_path.read_text(encoding="utf-8").splitlines())
        if agents_lines > AGENTS_MAX_LINES:
            problems.append(
                f"AGENTS.md: {agents_lines} lines exceeds {AGENTS_MAX_LINES}-line context budget"
            )

    workspace = load_workspace_info(root, problems)
    check_issue_template_prose(root, workspace, slug_cache, problems)
    check_workspace_crate_coverage(root, workspace, problems)
    check_security_forbid_unsafe_coverage(root, workspace, problems)
    check_large_rs_ratchet(root, workspace, problems)
    check_crate_entrypoint_docs(root, workspace, problems)
    check_fuzz_manifest_parity(root, problems)
    check_feature_map_routes(root, problems)
    skill_md_files = check_skills(root, problems)

    docs_dir = root / "docs"
    doc_md_candidates = (
        sorted(
            p
            for p in docs_dir.rglob("*")
            if (p.is_file() or p.is_symlink()) and p.suffix.lower() == ".md"
        )
        if docs_dir.is_dir()
        else []
    )
    doc_md_files: list[Path] = []
    for doc_file in doc_md_candidates:
        rel_doc = doc_file.relative_to(root).as_posix()
        if rel_doc not in APPROVED_DOCS_MD and not APPROVED_ADR_RE.match(rel_doc):
            problems.append(
                f"{rel_doc}: unapproved Markdown file under docs/ (allowed: {', '.join(sorted(APPROVED_DOCS_MD))}, or docs/adr/NNNN-slug.md); consolidate agent rules in AGENTS.md"
            )
            continue
        if doc_file.is_symlink():
            continue
        doc_md_files.append(doc_file)
        doc_size = _lf_byte_size(doc_file)
        budget = GENERATED_INDEX_MAX_BYTES if rel_doc == CRATE_INDEX_REL else DOCS_MAX_BYTES
        if doc_size > budget:
            problems.append(
                f"{rel_doc}: {doc_size} bytes exceeds {budget}-byte doc budget"
            )

    scanned_md_files: list[Path] = []
    for candidate in (
        *(root / rel for rel in REQUIRED_DOCS),
        *doc_md_files,
        *skill_md_files,
        *(root / rel for rel in OPTIONAL_LINK_DOCS),
    ):
        if (
            candidate.is_file()
            and not candidate.is_symlink()
            and candidate not in scanned_md_files
        ):
            scanned_md_files.append(candidate)

    prose_checked_resolved = {
        (root / rel).resolve() for rel in (*REQUIRED_DOCS, *OPTIONAL_LINK_DOCS)
    } | {df.resolve() for df in (*doc_md_files, *skill_md_files)}
    normative_set = (
        {(root / rel).resolve() for rel in (*NORMATIVE_PATH_DOCS, *OPTIONAL_NORMATIVE_DOCS)}
        | {df.resolve() for df in (*doc_md_files, *skill_md_files)}
    )

    for md_file in scanned_md_files:
        rel_doc = md_file.relative_to(root).as_posix()
        text = md_file.read_text(encoding="utf-8")
        non_fenced, fenced_blocks = iter_markdown_structure(text, rel_doc, problems)
        check_paths = md_file.resolve() in normative_set
        check_prose_style = md_file.resolve() in prose_checked_resolved

        for line_no, line in non_fenced:
            if check_prose_style:
                if "\u2014" in line or "\u2013" in line:
                    problems.append(
                        f"{rel_doc}:{line_no}: em/en dashes (`—` / `–`) are disallowed in normative docs; use commas, colons, or parentheses"
                    )
                if BOLD_INLINE_LIST_HEADER_RE.match(line):
                    problems.append(
                        f"{rel_doc}:{line_no}: `- **Label:**` bold inline list headers are disallowed; write direct prose or subheadings"
                    )
            code_spans, links = scan_line_spans_and_links(line)
            for link in links:
                check_relative_link(root, md_file, line_no, link, slug_cache, problems)
            if check_paths:
                for span in code_spans:
                    check_code_span_paths(
                        root, rel_doc, line_no, span, workspace, problems
                    )

        for open_line, info, block_lines in fenced_blocks:
            if info == "mermaid":
                check_mermaid_block(rel_doc, open_line, block_lines, problems)
            if check_paths:
                check_fenced_block_paths(
                    root, rel_doc, block_lines, workspace, problems
                )

    return problems


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[2],
        help="Repository root directory (defaults to two levels above this script).",
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()

    problems = check_repo(root)
    prefix = "::error::" if os.environ.get("GITHUB_ACTIONS") else "error: "
    for problem in problems:
        print(f"{prefix}{problem}")

    if not problems:
        print(
            f"OK: agent docs, thin pointers, Mermaid graphs, and crate paths verified in {root}"
        )
        return 0
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
