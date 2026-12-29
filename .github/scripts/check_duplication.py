#!/usr/bin/env python3
"""Detect cross-crate logic duplication and homonymous helpers with a downward ratchet.

Runs in ``.github/workflows/pr-rules.yml`` and locally:

    python3 .github/scripts/check_duplication.py

Two complementary detectors run across active workspace crates in the same
architectural layer (``feature-*``, ``store-*``, ``services*``):

1. Structural clone detector (rename-resistant): tokenizes non-UI production
   functions (>= 20 lines), normalizes local identifiers and function names
   while preserving control flow, types, method calls, and macros, and compares
   winnowed k-gram fingerprints between distinct crates in the same layer.
2. Homonymous helper detector: flags non-UI helper functions with identical
   ``(name, arity)`` repeated in >= 3 crates of the same layer.

Declarative GPUI rendering functions (``fn render*``, methods inside
``impl Render`` / ``impl RenderOnce``, and functions returning ``Div``,
``Stateful<Div>``, ``AnyElement``, or ``impl IntoElement``) are skipped to
avoid forcing premature visual abstractions.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
import sys

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import check_architecture as arch  # noqa: E402

DUPLICATION_BASELINE_REL = ".github/scripts/duplication_baseline.json"
UPDATE_HINT = "python3 .github/scripts/check_duplication.py --update-baselines"

MIN_CLONE_LINES = 20
MIN_CLONE_TOKENS = 40
SHINGLE_K = 12
WINNOW_WINDOW = 8
MIN_SHARED_FPS = 6
MIN_JACCARD = 0.70
MIN_SIZE_RATIO = 0.70
HOMONYM_MIN_CRATES = 3

UI_RETURN_MARKERS = (
    "Div",
    "AnyElement",
    "IntoElement",
)

EXCLUDED_HOMONYM_NAMES = frozenset({
    "new",
    "default",
    "fmt",
    "from",
    "try_from",
    "into",
    "drop",
    "clone",
    "register",
    "as_ref",
    "as_mut",
    "deref",
    "deref_mut",
    "eq",
    "ne",
    "cmp",
    "partial_cmp",
    "hash",
    "borrow",
    "index",
    "main",
    "focus_handle",
    "layer_name",
})

RUST_KEYWORDS = frozenset({
    "as", "async", "await", "break", "const", "continue", "crate", "dyn",
    "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in",
    "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "Some", "None", "Ok", "Err",
})

IMPL_RENDER_RE = re.compile(
    r"\bimpl\b[^{;]*\b(?:Render|RenderOnce)\s+for\b"
)
IMPL_TRAIT_RE = re.compile(
    r"\bimpl\b(?:<[^>{;]*>)?[^{;]*\bfor\b[^{;]*"
)
FN_SIG_RE = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\b")
TOKEN_RE = re.compile(
    r"[A-Za-z_][A-Za-z0-9_]*!|"
    r"[A-Za-z_][A-Za-z0-9_]*|"
    r"[0-9][0-9A-Za-z_.]*|"
    r"::|->|=>|==|!=|<=|>=|&&|\|\||\.\.=|\.\.|"
    r"[{}()\[\];,.:?+\-*/%&|^!<>=@]"
)


@dataclass(frozen=True)
class ExtractedFn:
    layer: str
    crate_dir: str
    rel_file: str
    name: str
    arity: int
    body_lines: int
    in_trait_impl: bool
    tokens: tuple[str, ...]
    fingerprints: frozenset[int]


def _layer_for_crate(rel_crate: str) -> str | None:
    if rel_crate.startswith("crates/feature-"):
        return "feature"
    if rel_crate.startswith("crates/store-"):
        return "store"
    if rel_crate == "crates/services" or rel_crate.startswith("crates/services-"):
        return "services"
    return None


def _is_ui_return_type(ret_text: str) -> bool:
    if not ret_text:
        return False
    return any(re.search(rf"\b{re.escape(marker)}\b", ret_text) for marker in UI_RETURN_MARKERS)


def _count_params(params_text: str) -> int:
    text = params_text.strip()
    if not text:
        return 0
    parts: list[str] = []
    depth = 0
    start = 0
    for idx, ch in enumerate(text):
        if ch in "([{<":
            depth += 1
        elif ch in ")]}>":
            depth = max(0, depth - 1)
        elif ch == "," and depth == 0:
            parts.append(text[start:idx].strip())
            start = idx + 1
    tail = text[start:].strip()
    if tail:
        parts.append(tail)
    count = 0
    for part in parts:
        cleaned = re.sub(r"^(?:&\s*(?:'[a-zA-Z_][a-zA-Z0-9_]*\s+)?(?:mut\s+)?|mut\s+)", "", part).strip()
        if cleaned == "self" or cleaned.startswith("self:"):
            continue
        if cleaned:
            count += 1
    return count


def _find_impl_ranges(prod: str, pattern: re.Pattern[str]) -> list[tuple[int, int]]:
    """Return ``(open_brace, close_brace)`` byte spans of matching ``impl`` blocks."""
    ranges: list[tuple[int, int]] = []
    n = len(prod)
    for match in pattern.finditer(prod):
        j = match.end()
        brace = -1
        while j < n:
            if prod[j] == "{":
                brace = j
                break
            if prod[j] == ";":
                break
            j += 1
        if brace == -1:
            continue
        depth = 1
        k = brace + 1
        while k < n and depth > 0:
            if prod[k] == "{":
                depth += 1
            elif prod[k] == "}":
                depth -= 1
            k += 1
        if depth == 0:
            ranges.append((brace, k))
    return ranges


def _find_render_impl_ranges(prod: str) -> list[tuple[int, int]]:
    return _find_impl_ranges(prod, IMPL_RENDER_RE)


def _in_ranges(pos: int, ranges: list[tuple[int, int]]) -> bool:
    return any(start <= pos < end for start, end in ranges)


def _normalize_body_tokens(body: str, fn_name: str) -> tuple[str, ...]:
    raw_tokens = TOKEN_RE.findall(body)
    norm: list[str] = []
    n = len(raw_tokens)
    for idx, tok in enumerate(raw_tokens):
        if tok == fn_name:
            norm.append("FN_SELF")
            continue
        if tok in RUST_KEYWORDS or tok.endswith("!"):
            norm.append(tok)
            continue
        if tok[0].isdigit():
            norm.append("NUM")
            continue
        if tok[0].isalpha() or tok[0] == "_":
            prev_tok = raw_tokens[idx - 1] if idx > 0 else ""
            next_tok = raw_tokens[idx + 1] if idx + 1 < n else ""
            # Preserve PascalCase types, path segments (`foo::bar`), and method calls (`.foo(`).
            if tok[0].isupper() or prev_tok == "::" or next_tok == "::":
                norm.append(tok)
            elif prev_tok == "." and next_tok in ("(", "::"):
                norm.append(tok)
            else:
                norm.append("ID")
            continue
        norm.append(tok)
    return tuple(norm)


def _winnow_fingerprints(tokens: tuple[str, ...]) -> frozenset[int]:
    if len(tokens) < SHINGLE_K:
        return frozenset()
    hashes: list[int] = []
    for i in range(len(tokens) - SHINGLE_K + 1):
        chunk = " ".join(tokens[i : i + SHINGLE_K]).encode("utf-8")
        digest = hashlib.blake2b(chunk, digest_size=8).digest()
        hashes.append(int.from_bytes(digest, "little"))
    if len(hashes) <= WINNOW_WINDOW:
        return frozenset({min(hashes)})
    selected: set[int] = set()
    for i in range(len(hashes) - WINNOW_WINDOW + 1):
        selected.add(min(hashes[i : i + WINNOW_WINDOW]))
    return frozenset(selected)


def extract_non_ui_functions(
    rs_file: Path,
    rel_file: str,
    crate_dir: str,
    layer: str,
) -> list[ExtractedFn]:
    """Extract production non-UI functions from ``rs_file``."""
    prod = arch._prod_source(rs_file)
    if not prod or "fn " not in prod:
        return []
    render_ranges = _find_render_impl_ranges(prod)
    trait_impl_ranges = _find_impl_ranges(prod, IMPL_TRAIT_RE)
    n = len(prod)
    out: list[ExtractedFn] = []
    for match in FN_SIG_RE.finditer(prod):
        name = match.group(1)
        fn_start = match.start()
        if name == "render" or name.startswith("render_"):
            continue
        if _in_ranges(fn_start, render_ranges):
            continue

        j = match.end()
        # Skip optional generic parameter list before `(`
        while j < n and prod[j].isspace():
            j += 1
        if j < n and prod[j] == "<":
            ang = 1
            j += 1
            while j < n and ang > 0:
                if prod[j] == "<":
                    ang += 1
                elif prod[j] == ">":
                    ang -= 1
                j += 1
            while j < n and prod[j].isspace():
                j += 1
        if j >= n or prod[j] != "(":
            continue

        param_start = j + 1
        pd = 1
        j += 1
        while j < n and pd > 0:
            if prod[j] == "(":
                pd += 1
            elif prod[j] == ")":
                pd -= 1
            j += 1
        if pd != 0:
            continue
        params_text = prod[param_start : j - 1]
        after_params = j

        # Find body `{` or `;`
        bd = 0
        body_open = -1
        while j < n:
            ch = prod[j]
            if ch == "[":
                bd += 1
            elif ch == "]":
                bd = max(0, bd - 1)
            elif ch == "{" and bd == 0:
                body_open = j
                break
            elif ch == ";" and bd == 0:
                break
            j += 1
        if body_open == -1:
            continue

        ret_segment = prod[after_params:body_open]
        ret_type = ret_segment.split("->", 1)[1].split("where", 1)[0].strip() if "->" in ret_segment else ""
        if _is_ui_return_type(ret_type):
            continue

        depth = 1
        k = body_open + 1
        while k < n and depth > 0:
            if prod[k] == "{":
                depth += 1
            elif prod[k] == "}":
                depth -= 1
            k += 1
        if depth != 0:
            continue

        body = prod[body_open:k]
        body_lines = sum(1 for ln in body.splitlines() if ln.strip())
        arity = _count_params(params_text)

        tokens: tuple[str, ...] = ()
        fps: frozenset[int] = frozenset()
        if body_lines >= MIN_CLONE_LINES:
            tokens = _normalize_body_tokens(body, name)
            if len(tokens) >= MIN_CLONE_TOKENS:
                fps = _winnow_fingerprints(tokens)

        out.append(
            ExtractedFn(
                layer=layer,
                crate_dir=crate_dir,
                rel_file=rel_file,
                name=name,
                arity=arity,
                body_lines=body_lines,
                in_trait_impl=_in_ranges(fn_start, trait_impl_ranges),
                tokens=tokens,
                fingerprints=fps,
            )
        )
    return out


def collect_duplication(root: Path, excluded: set[str]) -> tuple[dict[str, int], dict[str, int]]:
    """Return ``(homonyms, structural_clones)`` maps across active layered crates."""
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return {}, {}

    all_fns: list[ExtractedFn] = []
    for child in sorted(crates_dir.iterdir()):
        rel_crate = f"crates/{child.name}"
        if rel_crate in excluded or not child.is_dir():
            continue
        layer = _layer_for_crate(rel_crate)
        if layer is None:
            continue
        src_dir = child / "src"
        if not src_dir.is_dir():
            continue
        for rs_file in sorted(src_dir.rglob("*.rs")):
            rel_file = rs_file.relative_to(root).as_posix()
            if arch._is_test_path(rel_file):
                continue
            all_fns.extend(extract_non_ui_functions(rs_file, rel_file, rel_crate, layer))

    # 1. Homonymous helpers repeated in >= 3 distinct crates of the same layer.
    by_homonym: dict[tuple[str, str, int], set[str]] = {}
    for fn in all_fns:
        if fn.in_trait_impl or fn.name in EXCLUDED_HOMONYM_NAMES:
            continue
        by_homonym.setdefault((fn.layer, fn.name, fn.arity), set()).add(fn.crate_dir)
    homonyms: dict[str, int] = {
        f"{layer}:{name}/{arity}": len(crates)
        for (layer, name, arity), crates in sorted(by_homonym.items())
        if len(crates) >= HOMONYM_MIN_CRATES
    }

    # 2. Structural clones across distinct crates of the same layer via inverted index.
    by_layer: dict[str, list[ExtractedFn]] = {}
    for fn in all_fns:
        if len(fn.fingerprints) >= MIN_SHARED_FPS:
            by_layer.setdefault(fn.layer, []).append(fn)

    clones: dict[str, int] = {}
    for layer, fns in sorted(by_layer.items()):
        inv: dict[int, list[int]] = {}
        for idx, fn in enumerate(fns):
            for fp in fn.fingerprints:
                inv.setdefault(fp, []).append(idx)

        pair_shared: dict[tuple[int, int], int] = {}
        for indices in inv.values():
            if len(indices) < 2 or len(indices) > 25:
                continue
            for a_pos in range(len(indices)):
                i = indices[a_pos]
                crate_i = fns[i].crate_dir
                for b_pos in range(a_pos + 1, len(indices)):
                    j = indices[b_pos]
                    if fns[j].crate_dir == crate_i:
                        continue
                    pair = (i, j) if i < j else (j, i)
                    pair_shared[pair] = pair_shared.get(pair, 0) + 1

        for (i, j), shared in sorted(pair_shared.items()):
            if shared < MIN_SHARED_FPS:
                continue
            fi, fj = fns[i], fns[j]
            len_i, len_j = len(fi.tokens), len(fj.tokens)
            if min(len_i, len_j) / max(len_i, len_j) < MIN_SIZE_RATIO:
                continue
            union_size = len(fi.fingerprints) + len(fj.fingerprints) - shared
            if union_size <= 0:
                continue
            jaccard = shared / union_size
            if jaccard < MIN_JACCARD:
                continue
            left = f"{fi.rel_file}::{fi.name}"
            right = f"{fj.rel_file}::{fj.name}"
            a, b = sorted((left, right))
            clones[f"{layer}:{a} <=> {b}"] = 1

    return homonyms, clones


def check_repo(
    root: Path,
    *,
    notices: list[str] | None = None,
) -> list[str]:
    """Check cross-crate duplication against ``duplication_baseline.json``."""
    problems: list[str] = []
    _pkgs, _deps, _mans, root_toml = arch._load_active_crates(root, problems)
    excluded = {
        Path(p).as_posix().rstrip("/")
        for p in root_toml.get("workspace", {}).get("exclude", [])
    }

    baseline_path = root / DUPLICATION_BASELINE_REL
    base_homonyms: dict[str, int] = {}
    base_clones: dict[str, int] = {}
    if baseline_path.is_file():
        try:
            raw = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{DUPLICATION_BASELINE_REL}: failed to parse JSON ({exc})")
            return problems
        if isinstance(raw, dict):
            h = raw.get("homonyms", {})
            c = raw.get("structural_clones", {})
            if isinstance(h, dict):
                base_homonyms = {str(k): int(v) for k, v in h.items()}
            if isinstance(c, dict):
                base_clones = {str(k): int(v) for k, v in c.items()}

    obs_homonyms, obs_clones = collect_duplication(root, excluded)
    is_pr = os.environ.get("GITHUB_EVENT_NAME") == "pull_request"

    for key, count in sorted(obs_homonyms.items()):
        limit = base_homonyms.get(key)
        if limit is None:
            problems.append(
                f"duplication: helper `{key}` is duplicated across {count} crates in the same layer "
                "(>= 3); extract to a shared lower DAG layer (crates/core, crates/ui-kit, or crates/ui)"
            )
        elif count > limit:
            problems.append(
                f"duplication: helper `{key}` spread to {count} crates (baseline {limit} in {DUPLICATION_BASELINE_REL}); "
                "reuse or extract to a shared lower DAG layer instead of copying"
            )

    for key, limit in sorted(base_homonyms.items()):
        obs = obs_homonyms.get(key, 0)
        if obs == 0:
            msg = f"{DUPLICATION_BASELINE_REL}: homonym `{key}` is now eliminated (baseline {limit}); tighten via `{UPDATE_HINT}`"
            if is_pr and notices is not None:
                notices.append(msg)
            else:
                problems.append(msg)
        elif obs < limit:
            msg = f"{DUPLICATION_BASELINE_REL}: homonym `{key}` dropped to {obs} crates (baseline {limit}); tighten via `{UPDATE_HINT}`"
            if is_pr and notices is not None:
                notices.append(msg)
            else:
                problems.append(msg)

    for key in sorted(obs_clones):
        if key not in base_clones:
            problems.append(
                f"duplication: structural clone `{key}` detected across crates in the same layer; "
                "extract shared logic to a lower DAG layer (crates/core, crates/services, or crates/ui)"
            )

    for key in sorted(base_clones):
        if key not in obs_clones:
            msg = f"{DUPLICATION_BASELINE_REL}: structural clone `{key}` is now eliminated; tighten via `{UPDATE_HINT}`"
            if is_pr and notices is not None:
                notices.append(msg)
            else:
                problems.append(msg)

    return problems


def tighten_baseline(root: Path) -> int:
    """Strictly lower or remove entries in ``duplication_baseline.json``."""
    baseline_path = root / DUPLICATION_BASELINE_REL
    if not baseline_path.is_file():
        return 0
    try:
        original = baseline_path.read_text(encoding="utf-8")
        raw = json.loads(original)
    except (OSError, json.JSONDecodeError):
        return 0
    if not isinstance(raw, dict):
        return 0

    problems: list[str] = []
    _pkgs, _deps, _mans, root_toml = arch._load_active_crates(root, problems)
    if problems:
        return 0
    excluded = {
        Path(p).as_posix().rstrip("/")
        for p in root_toml.get("workspace", {}).get("exclude", [])
    }
    obs_homonyms, obs_clones = collect_duplication(root, excluded)

    changes = 0
    new_homonyms: dict[str, int] = {}
    for key, limit in sorted((raw.get("homonyms") or {}).items()):
        obs = obs_homonyms.get(key, 0)
        if obs <= 0:
            changes += 1
        elif obs < int(limit):
            new_homonyms[key] = obs
            changes += 1
        else:
            new_homonyms[key] = int(limit)

    new_clones: dict[str, int] = {}
    for key, limit in sorted((raw.get("structural_clones") or {}).items()):
        if key not in obs_clones:
            changes += 1
        else:
            new_clones[key] = int(limit)

    if changes > 0:
        rendered = json.dumps(
            {"homonyms": new_homonyms, "structural_clones": new_clones},
            indent=2,
            sort_keys=True,
        ) + "\n"
        if rendered != original:
            baseline_path.write_text(rendered, encoding="utf-8", newline="\n")
    return changes


def write_initial_baseline(root: Path) -> tuple[int, int]:
    """Snapshot current duplication into ``duplication_baseline.json``."""
    problems: list[str] = []
    _pkgs, _deps, _mans, root_toml = arch._load_active_crates(root, problems)
    excluded = {
        Path(p).as_posix().rstrip("/")
        for p in root_toml.get("workspace", {}).get("exclude", [])
    }
    homonyms, clones = collect_duplication(root, excluded)
    payload = {
        "homonyms": dict(sorted(homonyms.items())),
        "structural_clones": dict(sorted(clones.items())),
    }
    out = root / DUPLICATION_BASELINE_REL
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(payload, indent=2, sort_keys=True) + "\n", encoding="utf-8", newline="\n")
    return len(homonyms), len(clones)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[2],
        help="Repository root directory.",
    )
    parser.add_argument(
        "--update-baselines",
        action="store_true",
        help="Tighten duplication_baseline.json strictly downward.",
    )
    parser.add_argument(
        "--init-baseline",
        action="store_true",
        help="Generate initial duplication_baseline.json snapshot.",
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()

    if args.init_baseline:
        h_cnt, c_cnt = write_initial_baseline(root)
        print(f"Wrote {DUPLICATION_BASELINE_REL} ({h_cnt} homonyms, {c_cnt} structural clones)")
        return 0

    if args.update_baselines:
        changed = tighten_baseline(root)
        print(f"Tightened {DUPLICATION_BASELINE_REL} ({changed} change(s))" if changed else "Duplication baseline already tight.")

    notices: list[str] = []
    problems = check_repo(root, notices=notices)
    is_gha = bool(os.environ.get("GITHUB_ACTIONS"))
    notice_prefix = "::notice::" if is_gha else "notice: "
    err_prefix = "::error::" if is_gha else "error: "
    for note in notices:
        print(f"{notice_prefix}{note}")
    for problem in problems:
        print(f"{err_prefix}{problem}")
    if not problems:
        print(f"OK: cross-crate duplication ratchet verified in {root}")
        return 0
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
