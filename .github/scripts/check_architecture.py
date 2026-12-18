#!/usr/bin/env python3
"""Enforce Irori's executable architecture invariants in CI and locally.

Runs in ``.github/workflows/pr-rules.yml`` (both directly and via
``test_check_architecture.py``) and locally from the repository root:

    python3 .github/scripts/check_architecture.py

Checks performed:
1. Five-layer workspace dependency DAG across all active crates in ``Cargo.toml``.
2. Linux platform invariants: D-Bus crates (``zbus``, ``ashpd``, ``ksni``) must
   disable default features and never enable the ``tokio`` backend, including
   ``workspace = true`` entries resolved through ``[workspace.dependencies]``;
   ``crates/irori`` must never link ``webkit2gtk`` or ``gtk`` directly.
3. Orphan ``en.json`` localization key detection across the 7 UI crates (with
   explicit allowlist for verified dynamic ``format!`` prefixes).
4. Sync IO / subprocess / HTTP ratchet (``std::fs`` paths and imports,
   ``Command::new``, ``reqwest::``) on production code in ``crates/ui/src/`` and
   ``crates/feature-*/src/`` backed by ``.github/scripts/view_io_baseline.json``.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import sys
import tomllib

VIEW_IO_BASELINE_REL = ".github/scripts/view_io_baseline.json"

LAYER_1_ZERO = frozenset({"crates/core", "crates/secrets"})
LAYER_1_DEPOT = frozenset({"crates/depot"})
LAYER_2_PROTOCOL = frozenset({
    "crates/amazon",
    "crates/epic",
    "crates/gamejolt",
    "crates/gog",
    "crates/gog-galaxy",
    "crates/itch",
    "crates/launchers",
    "crates/msixvc",
    "crates/msstore",
    "crates/psn",
    "crates/recomp",
    "crates/retroachievements",
    "crates/romm",
    "crates/steam",
    "crates/xbox",
})
LAYER_3_DOMAIN = frozenset({
    "crates/app-update",
    "crates/engines",
    "crates/extras",
    "crates/file-achievements",
    "crates/ludusavi",
    "crates/mods",
    "crates/reshade",
    "crates/runtime",
    "crates/scripts",
    "crates/sunshine",
    "crates/sync",
    "crates/troubleshoot",
    "crates/web-downloads",
})
LAYER_4_SERVICES = frozenset({"crates/services"})
LAYER_5_UI_KIT = frozenset({"crates/ui-kit"})
LAYER_5_UI = frozenset({"crates/ui"})
LAYER_5_STANDALONE = frozenset({"crates/session", "crates/sign-in"})
LAYER_5_SHELL = frozenset({"crates/irori"})

# Pure UI primitives crate may only depend on `gpui-kit` at runtime/build time.
ALLOWED_UI_KIT_DEPS = frozenset({"gpui-kit"})

# Tracked cross-feature exception scheduled for removal in Phase 2.
ALLOWED_CROSS_FEATURE_DEPS: dict[str, frozenset[str]] = {
    "crates/feature-settings": frozenset({"irori-bigpicture"}),
}

DBUS_ASYNC_IO_CRATES = frozenset({"zbus", "ashpd", "ksni"})
FORBIDDEN_IRORI_LINUX_DEPS = frozenset({"webkit2gtk", "webkit2gtk-sys", "gtk", "gtk-sys"})

UI_LOCALE_CRATES = (
    "crates/ui",
    "crates/irori",
    "crates/feature-library",
    "crates/feature-game",
    "crates/feature-settings",
    "crates/feature-manage",
    "crates/feature-bigpicture",
)

# Verified `format!`-constructed i18n lookup prefixes.
DYNAMIC_I18N_PREFIXES = (
    "settings.presets.builtin.",
    "manage.engines.option.",
)

DISALLOWED_VIEW_IO_PATTERNS = (
    # `std::fs::read(...)` and `use std::fs;` (so `fs::read` cannot slip past).
    re.compile(r"\bstd::fs\b"),
    # `use std::{fs, io};`
    re.compile(r"\buse\s+std::\{[^}]*\bfs\b"),
    re.compile(r"\bCommand::new\b"),
    re.compile(r"\breqwest::"),
)
STRING_LITERAL_RE = re.compile(r'"([a-z][a-z0-9_.-]+)"')
MOD_TESTS_RE = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{")


def _load_active_crates(
    root: Path, problems: list[str]
) -> tuple[dict[str, str], dict[str, set[str]], dict[str, dict], dict]:
    """Return ``(rel->pkg, rel->dep_names, rel->toml_data, root_toml)``."""
    cargo_path = root / "Cargo.toml"
    if not cargo_path.is_file():
        return {}, {}, {}, {}
    try:
        root_toml = tomllib.loads(cargo_path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        problems.append(f"Cargo.toml: failed to parse TOML ({exc})")
        return {}, {}, {}, {}

    excluded = {
        Path(p).as_posix().rstrip("/")
        for p in root_toml.get("workspace", {}).get("exclude", [])
    }
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return {}, {}, {}, root_toml

    pkgs: dict[str, str] = {}
    deps_map: dict[str, set[str]] = {}
    manifests: dict[str, dict] = {}
    for child in sorted(crates_dir.iterdir()):
        rel = f"crates/{child.name}"
        manifest_path = child / "Cargo.toml"
        if rel in excluded or not child.is_dir() or not manifest_path.is_file():
            continue
        try:
            data = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
        except (OSError, tomllib.TOMLDecodeError) as exc:
            problems.append(f"{rel}/Cargo.toml: failed to parse TOML ({exc})")
            continue
        pkg = data.get("package", {}).get("name")
        if not isinstance(pkg, str) or not pkg:
            continue
        pkgs[rel] = pkg
        manifests[rel] = data
        deps: set[str] = set()
        for sec in ("dependencies", "build-dependencies"):
            for key, spec in (data.get(sec) or {}).items():
                name = spec.get("package", key) if isinstance(spec, dict) else key
                if isinstance(name, str):
                    deps.add(name)
        for target_cfg in (data.get("target") or {}).values():
            if not isinstance(target_cfg, dict):
                continue
            for sec in ("dependencies", "build-dependencies"):
                for key, spec in (target_cfg.get(sec) or {}).items():
                    name = spec.get("package", key) if isinstance(spec, dict) else key
                    if isinstance(name, str):
                        deps.add(name)
        deps_map[rel] = deps
    return pkgs, deps_map, manifests, root_toml


def check_five_layer_dag(
    pkgs: dict[str, str], deps_map: dict[str, set[str]], problems: list[str]
) -> None:
    """Enforce Irori's strict downward 5-layer workspace dependency DAG."""
    if not pkgs:
        return
    active_pkgs = set(pkgs.values())
    store_rels = {r for r in pkgs if r.startswith("crates/store-")}
    feature_rels = {r for r in pkgs if r.startswith("crates/feature-")}
    store_pkgs = {pkgs[r] for r in store_rels}
    domain_pkgs = {pkgs[r] for r in pkgs if r in LAYER_3_DOMAIN}
    ui_pkgs = {
        pkgs[r]
        for r in pkgs
        if r in LAYER_5_UI_KIT | LAYER_5_UI | feature_rels | LAYER_5_STANDALONE | LAYER_5_SHELL
    }
    known_fixed = (
        LAYER_1_ZERO
        | LAYER_1_DEPOT
        | LAYER_2_PROTOCOL
        | LAYER_3_DOMAIN
        | LAYER_4_SERVICES
        | LAYER_5_UI_KIT
        | LAYER_5_UI
        | LAYER_5_STANDALONE
        | LAYER_5_SHELL
    )

    for rel in sorted(pkgs):
        wd = deps_map.get(rel, set()) & active_pkgs
        if rel not in known_fixed and rel not in store_rels and rel not in feature_rels:
            problems.append(
                f"{rel}/Cargo.toml: active crate is not assigned to a layer in .github/scripts/check_architecture.py"
            )
            continue
        if rel in LAYER_1_ZERO and wd:
            problems.append(
                f"{rel}/Cargo.toml: foundation crate must have zero workspace deps (found: {', '.join(sorted(wd))})"
            )
        elif rel in LAYER_1_DEPOT:
            bad = wd - {"irori-core"}
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: depot may only depend on irori-core (found: {', '.join(sorted(bad))})"
                )
        elif rel in LAYER_2_PROTOCOL:
            bad = wd & ({"irori-core", "irori-services"} | domain_pkgs | store_pkgs | ui_pkgs)
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: protocol crate must not depend on core/domain/store/services/UI (found: {', '.join(sorted(bad))})"
                )
        elif rel in LAYER_3_DOMAIN:
            bad = wd & ({"irori-services"} | store_pkgs | ui_pkgs)
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: domain crate must not depend on store/services/UI (found: {', '.join(sorted(bad))})"
                )
        elif rel in LAYER_4_SERVICES:
            bad = wd & (store_pkgs | ui_pkgs)
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: services facade must not depend on store-* or UI crates (found: {', '.join(sorted(bad))})"
                )
        elif rel == "crates/feature-bigpicture":
            bad = wd & store_pkgs
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: irori-bigpicture must stay decoupled from store-* crates (found: {', '.join(sorted(bad))})"
                )
        elif rel in feature_rels:
            other_features = {pkgs[r] for r in feature_rels if r != rel}
            other_features -= ALLOWED_CROSS_FEATURE_DEPS.get(rel, frozenset())
            bad = wd & other_features
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: feature crates must stay independent (found: {', '.join(sorted(bad))})"
                )
        elif rel in LAYER_5_UI_KIT:
            if wd:
                problems.append(
                    f"{rel}/Cargo.toml: pure UI kit crate must have zero workspace deps (found: {', '.join(sorted(wd))})"
                )
            bad_ext = (deps_map.get(rel, set()) - active_pkgs) - ALLOWED_UI_KIT_DEPS
            if bad_ext:
                problems.append(
                    f"{rel}/Cargo.toml: pure UI kit crate may only depend on {', '.join(sorted(ALLOWED_UI_KIT_DEPS))} (found: {', '.join(sorted(bad_ext))})"
                )
        elif rel in LAYER_5_STANDALONE and wd:
            problems.append(
                f"{rel}/Cargo.toml: standalone helper crate must have zero workspace deps (found: {', '.join(sorted(wd))})"
            )


def _iter_dep_specs(manifest: dict):
    for sec in ("dependencies", "build-dependencies", "dev-dependencies"):
        for key, spec in (manifest.get(sec) or {}).items():
            yield sec, key, spec
    for target_cfg in (manifest.get("target") or {}).values():
        if not isinstance(target_cfg, dict):
            continue
        for sec in ("dependencies", "build-dependencies", "dev-dependencies"):
            for key, spec in (target_cfg.get(sec) or {}).items():
                yield sec, key, spec


def _resolve_dep_spec(key: str, spec, ws_deps: dict):
    """Return ``(package, default_features, features)`` for a dependency entry.

    ``workspace = true`` entries inherit ``package`` and ``default-features``
    from ``[workspace.dependencies]`` (Cargo ignores a member's attempt to
    turn default features back off) and add the member's ``features`` on top.
    """
    if isinstance(spec, str):
        return key, True, []
    if not isinstance(spec, dict):
        return key, True, []
    member_features = list(spec.get("features") or [])
    if spec.get("workspace") is True:
        ws_spec = ws_deps.get(key, {})
        if isinstance(ws_spec, str):
            ws_spec = {"version": ws_spec}
        if not isinstance(ws_spec, dict):
            ws_spec = {}
        spec = ws_spec
        member_features = [*(ws_spec.get("features") or []), *member_features]
    package = spec.get("package", key)
    default_features = spec.get("default-features", spec.get("default_features", True))
    return package, default_features, member_features


def check_linux_invariants(
    manifests: dict[str, dict],
    deps_map: dict[str, set[str]],
    problems: list[str],
    root_toml: dict | None = None,
) -> None:
    """Ensure D-Bus crates use async-io without tokio and irori avoids WebKitGTK/GTK3."""
    irori_deps = deps_map.get("crates/irori", set())
    bad_irori = irori_deps & FORBIDDEN_IRORI_LINUX_DEPS
    if bad_irori:
        problems.append(
            f"crates/irori/Cargo.toml: must never depend directly on {', '.join(sorted(bad_irori))} (keep WebKitGTK isolated in crates/sign-in)"
        )

    ws_deps = (root_toml or {}).get("workspace", {}).get("dependencies", {}) or {}
    for rel, manifest in sorted(manifests.items()):
        for _, key, spec in _iter_dep_specs(manifest):
            pkg_name, default_features, features = _resolve_dep_spec(key, spec, ws_deps)
            if pkg_name not in DBUS_ASYNC_IO_CRATES:
                continue
            if default_features is not False:
                problems.append(
                    f"{rel}/Cargo.toml: `{pkg_name}` must specify `default-features = false` with `async-io`, never the tokio backend (set it in `[workspace.dependencies]` when using `workspace = true`)"
                )
            if "tokio" in features:
                problems.append(
                    f"{rel}/Cargo.toml: `{pkg_name}` must not enable the `tokio` feature (panics across GPUI threads)"
                )


def check_orphan_i18n_keys(
    root: Path, excluded: set[str], problems: list[str]
) -> None:
    """Flag keys in UI crates' ``locales/en.json`` not referenced anywhere in active ``src/``."""
    present_catalogs = [
        (rel, root / rel / "locales" / "en.json")
        for rel in UI_LOCALE_CRATES
        if (root / rel / "locales" / "en.json").is_file()
    ]
    if not present_catalogs:
        return

    all_literals: set[str] = set()
    crates_dir = root / "crates"
    if crates_dir.is_dir():
        for child in crates_dir.iterdir():
            rel = f"crates/{child.name}"
            src_dir = child / "src"
            if rel in excluded or not src_dir.is_dir():
                continue
            for rs_file in src_dir.rglob("*.rs"):
                try:
                    txt = rs_file.read_text(encoding="utf-8", errors="replace")
                except OSError:
                    continue
                all_literals.update(STRING_LITERAL_RE.findall(txt))

    for rel, en_path in present_catalogs:
        try:
            catalog = json.loads(en_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{rel}/locales/en.json: failed to parse JSON ({exc})")
            continue
        if not isinstance(catalog, dict):
            continue
        for key in sorted(catalog):
            if any(key.startswith(prefix) for prefix in DYNAMIC_I18N_PREFIXES):
                continue
            if key not in all_literals:
                problems.append(
                    f"{rel}/locales/en.json: orphan localization key `{key}` is not referenced in any active crate src/"
                )


def _is_test_path(rel: str) -> bool:
    return (
        "/tests/" in rel
        or rel.endswith("/tests.rs")
        or rel.endswith("_tests.rs")
        or rel.endswith("_test.rs")
        or "/pass2_ui_tests/" in rel
        or "/pass2_tests/" in rel
    )


def _count_prod_view_io(rs_file: Path) -> int:
    """Count disallowed IO lines outside ``#[cfg(test)] mod ... { }`` bodies.

    Test module bodies are skipped by brace depth, so production code after a
    test module still counts. A lone ``{`` or ``}`` inside a string literal in
    a test module can misalign the depth; split such tests into ``tests.rs``.
    """
    try:
        lines = rs_file.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        return 0
    count = 0
    cfg_test_pending = False
    skip_depth = 0
    for line in lines:
        code = line.split("//", 1)[0]
        stripped = code.strip()
        if skip_depth > 0:
            skip_depth += code.count("{") - code.count("}")
            continue
        if stripped.startswith("#[cfg(test)]"):
            cfg_test_pending = True
            continue
        if cfg_test_pending:
            if MOD_TESTS_RE.match(code):
                cfg_test_pending = False
                skip_depth = max(code.count("{") - code.count("}"), 0)
                continue
            if stripped and not stripped.startswith("#["):
                cfg_test_pending = False
        count += sum(1 for pat in DISALLOWED_VIEW_IO_PATTERNS if pat.search(code))
    return count


def check_view_io_ratchet(root: Path, problems: list[str]) -> None:
    """Block new ``std::fs::``, ``Command::new``, or ``reqwest::`` in ``crates/ui`` and ``crates/feature-*``."""
    baseline_path = root / VIEW_IO_BASELINE_REL
    baseline: dict[str, int] = {}
    if baseline_path.is_file():
        try:
            raw = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{VIEW_IO_BASELINE_REL}: failed to parse JSON ({exc})")
            return
        if isinstance(raw, dict):
            baseline = {str(k): int(v) for k, v in raw.items()}

    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return

    observed: dict[str, int] = {}
    for child in sorted(crates_dir.iterdir()):
        if not child.is_dir():
            continue
        if child.name not in ("ui", "ui-kit") and not child.name.startswith("feature-"):
            continue
        src_dir = child / "src"
        if not src_dir.is_dir():
            continue
        for rs_file in sorted(src_dir.rglob("*.rs")):
            rel = rs_file.relative_to(root).as_posix()
            if _is_test_path(rel):
                continue
            hits = _count_prod_view_io(rs_file)
            if hits > 0:
                observed[rel] = hits

    for rel, hits in sorted(observed.items()):
        limit = baseline.get(rel, 0)
        if hits > limit:
            if limit == 0:
                problems.append(
                    f"{rel}: introduces {hits} direct std::fs/Command/reqwest call(s) in a UI/feature crate; dispatch IO off the GPUI thread via irori_ui::run"
                )
            else:
                problems.append(
                    f"{rel}: {hits} direct std::fs/Command/reqwest call(s) exceeds baseline {limit} in {VIEW_IO_BASELINE_REL}"
                )

    for rel, limit in sorted(baseline.items()):
        if not (root / rel).is_file():
            problems.append(
                f"{VIEW_IO_BASELINE_REL}: `{rel}` no longer exists; remove it from the baseline"
            )
        elif observed.get(rel, 0) == 0:
            problems.append(
                f"{VIEW_IO_BASELINE_REL}: `{rel}` now has 0 direct IO calls (baseline {limit}); remove it from the baseline"
            )


def check_repo(root: Path) -> list[str]:
    problems: list[str] = []
    pkgs, deps_map, manifests, root_toml = _load_active_crates(root, problems)
    excluded = {
        Path(p).as_posix().rstrip("/")
        for p in root_toml.get("workspace", {}).get("exclude", [])
    }
    check_five_layer_dag(pkgs, deps_map, problems)
    check_linux_invariants(manifests, deps_map, problems, root_toml)
    check_orphan_i18n_keys(root, excluded, problems)
    check_view_io_ratchet(root, problems)
    return problems


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[2],
        help="Repository root directory.",
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()
    problems = check_repo(root)
    prefix = "::error::" if os.environ.get("GITHUB_ACTIONS") else "error: "
    for problem in problems:
        print(f"{prefix}{problem}")
    if not problems:
        print(
            f"OK: architecture DAG, Linux invariants, view IO ratchet, and i18n keys verified in {root}"
        )
        return 0
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
