#!/usr/bin/env python3
"""Detect unused inter-crate free ``pub`` items with a downward ratchet.

In a ``publish = false`` Cargo workspace, ``rustc`` disables ``dead_code``
warnings on every ``pub`` item in library crates. This script flags free
top-level/module ``pub`` items (>= 5 chars) that have zero references in any
other workspace crate, binary entrypoint, test, bench, example, or ``fuzz/``
target, forcing contributors to use ``pub(crate)`` or remove dead APIs.

Calibrated for zero false positives without a full type-checker:
- Analyzes only free module-level items (``pub fn``, ``pub struct``,
  ``pub enum``, ``pub trait``, ``pub type``) outside ``impl`` and ``trait``
  blocks.
- Ignores ``pub(crate)`` / ``pub(super)``, ``pub use`` re-exports, macro
  invocations/definitions, ``#[no_mangle]`` / ``extern "C"`` items, and items
  or files gated by ``#[cfg(target_os = ...)]``, ``#[cfg(unix)]``,
  ``#[cfg(windows)]``, ``#[cfg(target_arch = ...)]``, or ``#[cfg(feature = ...)]``.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import sys

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import check_architecture as arch  # noqa: E402

UNUSED_PUB_BASELINE_REL = ".github/scripts/unused_pub_baseline.json"
UPDATE_HINT = "python3 .github/scripts/check_unused_pub.py --update-baselines"
MIN_IDENT_LEN = 5

IDENT_RE = re.compile(r"\b[A-Za-z_][A-Za-z0-9_]*\b")
PLATFORM_CFG_RE = re.compile(
    r"\b(?:target_os|target_arch|target_family|unix|windows|feature)\b"
)
EXPORT_ATTR_RE = re.compile(r"\b(?:no_mangle|export_name)\b")
FREE_PUB_DECL_RE = re.compile(
    r"^pub\s+(?:(?:async|const|unsafe)\s+)*(?:fn|struct|enum|trait|type)\s+([A-Za-z_][A-Za-z0-9_]*)\b"
)
MOD_DECL_RE = re.compile(r"^(?:pub(?:\([^)]*\))?\s+)?mod\s+[A-Za-z_][A-Za-z0-9_]*\s*\{")
IMPL_OR_TRAIT_RE = re.compile(r"^(?:unsafe\s+)?(?:pub(?:\([^)]*\))?\s+)?(?:impl|trait)\b")
EXTERN_C_RE = re.compile(r"\bextern\s+\"")
MACRO_CALL_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_:]*!\s*[(\[{]")


def _strip_comments_only(src: str) -> str:
    """Strip ``//`` and ``/* ... */`` comments while preserving identifiers in code."""
    return arch._strip_comments_and_strings(src)


def _has_platform_cfg(attrs: list[str]) -> bool:
    for attr in attrs:
        s = attr.strip()
        if (s.startswith("cfg(") or s.startswith("cfg_attr(")) and PLATFORM_CFG_RE.search(s):
            return True
    return False


def _has_export_attr(attrs: list[str]) -> bool:
    return any(EXPORT_ATTR_RE.search(a) for a in attrs)


def _skip_balanced_item(src: str, start: int) -> int:
    """Advance past a Rust item ending in balanced ``{ ... }`` or top-level ``;``."""
    n = len(src)
    i = start
    brace = 0
    paren = 0
    bracket = 0
    while i < n:
        c = src[i]
        if c == "(":
            paren += 1
        elif c == ")":
            paren = max(0, paren - 1)
        elif c == "[":
            bracket += 1
        elif c == "]":
            bracket = max(0, bracket - 1)
        elif c == "{":
            brace += 1
        elif c == "}":
            brace -= 1
            if brace <= 0:
                return i + 1
        elif c == ";" and brace == 0 and paren == 0 and bracket == 0:
            return i + 1
        i += 1
    return n


def extract_free_pub_items(rs_file: Path) -> list[str]:
    """Extract free module-level ``pub`` item names (>= 5 chars) from ``rs_file``."""
    try:
        raw = rs_file.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return []
    cleaned = arch._strip_test_items(arch._strip_comments_and_strings(raw))
    if "pub " not in cleaned:
        return []

    n = len(cleaned)
    i = 0
    pending_outer: list[str] = []
    # Stack of active scopes; "mod" allows extracting free pub items inside it,
    # while "skip" (impl/trait/fn/etc.) is skipped as a whole.
    mod_depth = 0
    found: list[str] = []

    while i < n:
        ch = cleaned[i]
        if ch.isspace():
            i += 1
            continue

        if ch == "}":
            pending_outer = []
            if mod_depth > 0:
                mod_depth -= 1
            i += 1
            continue

        # Inner `#![...]` or outer `#[...]` attribute
        if ch == "#" and i + 1 < n and (
            cleaned[i + 1] == "["
            or (cleaned[i + 1] == "!" and i + 2 < n and cleaned[i + 2] == "[")
        ):
            is_inner = cleaned[i + 1] == "!"
            start = i + (3 if is_inner else 2)
            depth = 1
            j = start
            while j < n and depth > 0:
                if cleaned[j] == "[":
                    depth += 1
                elif cleaned[j] == "]":
                    depth -= 1
                j += 1
            inner = cleaned[start : j - 1]
            if is_inner:
                # File-level or module-level platform cfg skips the whole file/module.
                if _has_platform_cfg([inner]) and mod_depth == 0:
                    return []
            else:
                pending_outer.append(inner)
            i = j
            continue

        # Read statement/item header slice for classification
        snippet = cleaned[i : min(n, i + 240)]

        # Platform-gated item or module: skip entire item cleanly.
        if _has_platform_cfg(pending_outer):
            pending_outer = []
            i = _skip_balanced_item(cleaned, i)
            continue

        # Inline `mod name { ... }`: descend so free pub items inside are inspected.
        mod_match = MOD_DECL_RE.match(snippet)
        if mod_match:
            pending_outer = []
            mod_depth += 1
            i += mod_match.end()
            continue

        # Macro definitions or macro invocations: skip entire body.
        if snippet.startswith("macro_rules!") or MACRO_CALL_RE.match(snippet):
            pending_outer = []
            i = _skip_balanced_item(cleaned, i)
            continue

        # `impl` blocks and `trait` bodies: never inspect methods inside `impl`;
        # for `pub trait Name`, record the trait name itself then skip its body.
        pub_match = FREE_PUB_DECL_RE.match(snippet)
        if pub_match:
            item_name = pub_match.group(1)
            is_export = _has_export_attr(pending_outer) or bool(EXTERN_C_RE.search(snippet.split("{", 1)[0].split(";", 1)[0]))
            if not is_export and len(item_name) >= MIN_IDENT_LEN and item_name != "main":
                found.append(item_name)
            pending_outer = []
            i = _skip_balanced_item(cleaned, i)
            continue

        if IMPL_OR_TRAIT_RE.match(snippet):
            pending_outer = []
            i = _skip_balanced_item(cleaned, i)
            continue

        # Any other top-level/module item (`pub use`, `use`, `fn`, `struct`, `const`, `static`, etc.)
        pending_outer = []
        i = _skip_balanced_item(cleaned, i)

    return found


def _idents_in_file(rs_file: Path) -> set[str]:
    try:
        raw = rs_file.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return set()
    cleaned = _strip_comments_only(raw)
    return {tok for tok in IDENT_RE.findall(cleaned) if len(tok) >= MIN_IDENT_LEN}


def collect_unused_pub(root: Path, excluded: set[str]) -> dict[str, int]:
    """Return ``"crates/<slug>/src/...::ItemName": 1`` for free pub items with no external reference."""
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return {}

    # Track per-crate library identifiers and global external consumer identifiers.
    crate_lib_idents: dict[str, set[str]] = {}
    global_external_idents: set[str] = set()
    declared_items: list[tuple[str, str, str]] = []  # (crate_dir, rel_file, item_name)

    for child in sorted(crates_dir.iterdir()):
        if not child.is_dir():
            continue
        rel_crate = f"crates/{child.name}"
        is_excluded = rel_crate in excluded
        src_dir = child / "src"
        is_lib_crate = (src_dir / "lib.rs").is_file()

        lib_idents: set[str] = set()
        if src_dir.is_dir():
            for rs_file in sorted(src_dir.rglob("*.rs")):
                rel_file = rs_file.relative_to(root).as_posix()
                idents = _idents_in_file(rs_file)
                if is_excluded:
                    global_external_idents |= idents
                    continue
                if rs_file == src_dir / "main.rs" and is_lib_crate:
                    # A crate's binary target consumes its own library target externally.
                    global_external_idents |= idents
                else:
                    lib_idents |= idents
                if is_lib_crate and rs_file != src_dir / "main.rs" and not arch._is_test_path(rel_file):
                    for item_name in extract_free_pub_items(rs_file):
                        declared_items.append((rel_crate, rel_file, item_name))

        if not is_excluded:
            crate_lib_idents[rel_crate] = lib_idents

        # Integration tests, benches, and examples consume library crates externally.
        for extra_sub in ("tests", "benches", "examples"):
            sub_dir = child / extra_sub
            if sub_dir.is_dir():
                for rs_file in sub_dir.rglob("*.rs"):
                    global_external_idents |= _idents_in_file(rs_file)

    for top_extra in ("tests", "fuzz"):
        extra_dir = root / top_extra
        if extra_dir.is_dir():
            for rs_file in extra_dir.rglob("*.rs"):
                global_external_idents |= _idents_in_file(rs_file)

    # Count in how many active crates each identifier appears.
    ident_crate_count: dict[str, int] = {}
    for idents in crate_lib_idents.values():
        for ident in idents:
            ident_crate_count[ident] = ident_crate_count.get(ident, 0) + 1

    unused: dict[str, int] = {}
    for rel_crate, rel_file, item_name in declared_items:
        if item_name in global_external_idents:
            continue
        # Appears in at least one other active crate's src/ besides `rel_crate`.
        count = ident_crate_count.get(item_name, 0)
        in_own = 1 if item_name in crate_lib_idents.get(rel_crate, set()) else 0
        if count - in_own > 0:
            continue
        unused[f"{rel_file}::{item_name}"] = 1

    return unused


def check_repo(
    root: Path,
    *,
    notices: list[str] | None = None,
) -> list[str]:
    """Validate unused free ``pub`` items against ``unused_pub_baseline.json``."""
    problems: list[str] = []
    _pkgs, _deps, _mans, root_toml = arch._load_active_crates(root, problems)
    excluded = {
        Path(p).as_posix().rstrip("/")
        for p in root_toml.get("workspace", {}).get("exclude", [])
    }

    baseline_path = root / UNUSED_PUB_BASELINE_REL
    baseline: dict[str, int] = {}
    if baseline_path.is_file():
        try:
            raw = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{UNUSED_PUB_BASELINE_REL}: failed to parse JSON ({exc})")
            return problems
        if isinstance(raw, dict):
            baseline = {str(k): int(v) for k, v in raw.items()}

    observed = collect_unused_pub(root, excluded)
    is_pr = os.environ.get("GITHUB_EVENT_NAME") == "pull_request"

    for key in sorted(observed):
        if key not in baseline:
            problems.append(
                f"{key}: free `pub` item has no external consumer in any other crate, binary, test, or fuzz target; "
                "narrow visibility to `pub(crate)` or remove dead code"
            )

    for key in sorted(baseline):
        if key not in observed:
            rel_file = key.split("::", 1)[0]
            if not (root / rel_file).is_file():
                problems.append(
                    f"{UNUSED_PUB_BASELINE_REL}: `{key}` references removed file; tighten via `{UPDATE_HINT}`"
                )
            else:
                msg = f"{UNUSED_PUB_BASELINE_REL}: `{key}` is now used externally or narrowed/removed; tighten via `{UPDATE_HINT}`"
                if is_pr and notices is not None:
                    notices.append(msg)
                else:
                    problems.append(msg)

    return problems


def tighten_baseline(root: Path) -> int:
    """Remove resolved keys from ``unused_pub_baseline.json`` without adding new ones."""
    baseline_path = root / UNUSED_PUB_BASELINE_REL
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
    observed = collect_unused_pub(root, excluded)

    updated: dict[str, int] = {}
    changes = 0
    for key, limit in sorted(raw.items()):
        if key in observed:
            updated[key] = int(limit)
        else:
            changes += 1

    if changes > 0:
        rendered = json.dumps(updated, indent=2, sort_keys=True) + "\n"
        if rendered != original:
            baseline_path.write_text(rendered, encoding="utf-8", newline="\n")
    return changes


def write_initial_baseline(root: Path) -> int:
    problems: list[str] = []
    _pkgs, _deps, _mans, root_toml = arch._load_active_crates(root, problems)
    excluded = {
        Path(p).as_posix().rstrip("/")
        for p in root_toml.get("workspace", {}).get("exclude", [])
    }
    observed = collect_unused_pub(root, excluded)
    out = root / UNUSED_PUB_BASELINE_REL
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(observed, indent=2, sort_keys=True) + "\n", encoding="utf-8", newline="\n")
    return len(observed)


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
        help="Tighten unused_pub_baseline.json strictly downward.",
    )
    parser.add_argument(
        "--init-baseline",
        action="store_true",
        help="Generate initial unused_pub_baseline.json snapshot.",
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()

    if args.init_baseline:
        count = write_initial_baseline(root)
        print(f"Wrote {UNUSED_PUB_BASELINE_REL} ({count} grandfathered free pub items)")
        return 0

    if args.update_baselines:
        changed = tighten_baseline(root)
        print(f"Tightened {UNUSED_PUB_BASELINE_REL} ({changed} removed)" if changed else "Unused-pub baseline already tight.")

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
        print(f"OK: inter-crate unused free pub ratchet verified in {root}")
        return 0
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
