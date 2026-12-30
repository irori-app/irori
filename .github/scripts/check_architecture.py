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
3. Auto-discovered ``crates/*/locales/en.json`` localization validation:
   flags orphan keys not referenced anywhere in active ``src/`` (with explicit
   allowlist for verified dynamic ``format!`` prefixes) and blocks duplicate
   keys across any two catalogs.
4. Absolute ban on direct sync IO / subprocess / HTTP calls (``std::fs`` paths
   and imports, ``Command::new``, ``reqwest::``) in production code under
   ``crates/ui/src/``, ``crates/ui-kit/src/``, ``crates/ui-desktop/src/``,
   ``crates/ui-dialogs/src/``, ``crates/ui-bigpicture/src/``, ``crates/ui-studio/src/``, ``crates/ui-widgets/src/``, and
   ``crates/feature-*/src/`` (zero-tolerance; ``view_io_baseline.json`` is
   removed and rejected if recreated).
5. Production lint suppression ratchet (``#[allow(...)]``, ``#[expect(...)]``,
   and ``cfg_attr`` equivalents outside test items) across all active crates
   backed by ``.github/scripts/lint_suppressions_baseline.json``.
6. Feature-to-store/protocol dependency ratchet on ``crates/feature-*`` crates
   backed by ``.github/scripts/feature_store_deps_baseline.json``.
7. Production function length ratchet (200-line ceiling per function outside
   test items) backed by ``.github/scripts/large_fn_baseline.json``.
8. Production silent discard ratchet (``let _ =`` outside test items) backed by
   ``.github/scripts/silent_discard_baseline.json``.
9. ``libmimalloc-sys`` ABI audit check ensuring ``Cargo.lock`` matches the
   audited version in ``crates/irori/src/allocator.rs`` while hardcoded
   ``MI_OPTION_*`` indices remain present.
10. Crate-root ``#![forbid(unsafe_code)]`` enforcement for the crates
    contracted in ``SECURITY.md`` and ``AGENTS.md``.
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import os
from pathlib import Path
import re
import sys
import tomllib

VIEW_IO_BASELINE_REL = ".github/scripts/view_io_baseline.json"
LINT_SUPPRESSIONS_BASELINE_REL = ".github/scripts/lint_suppressions_baseline.json"
FEATURE_STORE_DEPS_BASELINE_REL = ".github/scripts/feature_store_deps_baseline.json"
LARGE_FN_BASELINE_REL = ".github/scripts/large_fn_baseline.json"
LARGE_FN_CEILING = 200
SILENT_DISCARD_BASELINE_REL = ".github/scripts/silent_discard_baseline.json"
CRATE_LOC_BASELINE_REL = ".github/scripts/crate_loc_baseline.json"
CRATE_LOC_CEILING = 25_000
SERVICES_API_BASELINE_REL = ".github/scripts/services_api_baseline.json"
HUB_COUPLING_BASELINE_REL = ".github/scripts/hub_coupling_baseline.json"
HUB_API_BASELINE_REL = ".github/scripts/hub_api_baseline.json"
INTEGRATION_TESTS_BASELINE_REL = ".github/scripts/integration_tests_baseline.json"
INTEGRATION_TESTS_CEILING = 1
UI_SPAWN_BASELINE_REL = ".github/scripts/ui_spawn_baseline.json"
FEATURE_LEAF_MAX_FAN_OUT = 10
STORE_LEAF_MAX_FAN_IN = 1
HUB_API_CRATES = ("crates/core", "crates/ui")
ALLOCATOR_REL = "crates/irori/src/allocator.rs"
CODEOWNERS_REL = ".github/CODEOWNERS"
STRICT_RATIO_SLACK = 0.05
UPDATE_BASELINES_HINT = "python3 .github/scripts/check_architecture.py --update-baselines"

PUB_API_ITEM_RE = re.compile(
    r"^\s*pub\s+(?:(?:async|const|unsafe)\s+)?(?:fn|struct|enum|trait|type)\s+", re.M
)
RENDER_FN_RE = re.compile(r"\bfn\s+render\s*(?:<[^>]*>)?\s*\(")
DISALLOWED_RENDER_HOTPATH_PATTERNS = (
    (".sort_by", re.compile(r"\.sort_by\b")),
    (".sort_unstable_by", re.compile(r"\.sort_unstable_by\b")),
    ("serde_json::", re.compile(r"\bserde_json::")),
    ("toml::", re.compile(r"\btoml::")),
    ("Regex::new", re.compile(r"\bRegex::new\b")),
)
DISALLOWED_UI_SPAWN_PATTERNS = (
    re.compile(r"\btokio::time::interval\b"),
    re.compile(r"\b(?:std::)?thread::spawn\b"),
    re.compile(r"\btokio::spawn\b"),
)

FORBID_UNSAFE_CRATES = frozenset({
    "crates/addon-options",
    "crates/battlenet",
    "crates/ext-host",
    "crates/extensions",
    "crates/feature-bigpicture",
    "crates/feature-bp-store",
    "crates/feature-bp-tuning",
    "crates/feature-extensions",
    "crates/framegen",
    "crates/helper-ipc",
    "crates/media-hls",
    "crates/packs",
    "crates/rich-text",
    "crates/service-types",
    "crates/services",
    "crates/services-backups",
    "crates/services-discover",
    "crates/services-emulation",
    "crates/services-hardware",
    "crates/services-media-tuning",
    "crates/services-metadata",
    "crates/services-mods",
    "crates/services-prefixes",
    "crates/services-userdata",
    "crates/services-web-downloads",
    "crates/settings-schema",
    "crates/steam-controller",
    "crates/store-battlenet",
    "crates/store-extension",
    "crates/tact",
    "crates/test-server",
    "crates/ui",
    "crates/ui-bigpicture",
    "crates/ui-widgets", "crates/ui-studio",
    "crates/ui-dialogs",
})
FORBID_UNSAFE_RE = re.compile(r"#!\[\s*forbid\s*\(\s*unsafe_code\s*\)\s*\]")

LAYER_1_ZERO = frozenset({"crates/core", "crates/helper-ipc", "crates/rich-text", "crates/secrets", "crates/test-server"})
LAYER_1_CORE_EXT = frozenset({"crates/core-io", "crates/service-types", "crates/settings-schema"})
LAYER_1_DEPOT = frozenset({"crates/depot"})
LAYER_2_PROTOCOL = frozenset({
    "crates/amazon",
    "crates/battlenet",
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
    "crates/tact",
    "crates/xbox",
})
LAYER_3_DOMAIN = frozenset({
    "crates/addon-options",
    "crates/app-update",
    "crates/engines",
    "crates/extensions",
    "crates/extras",
    "crates/file-achievements",
    "crates/framegen",
    "crates/gamepad",
    "crates/ludusavi",
    "crates/media-hls",
    "crates/mods",
    "crates/packs",
    "crates/platform",
    "crates/reshade",
    "crates/rtss",
    "crates/runtime",
    "crates/scripts",
    "crates/steam-controller",
    "crates/sunshine",
    "crates/sync",
    "crates/troubleshoot",
    "crates/web-downloads",
    "crates/windows-sandbox",
})
LAYER_4_STORE_ADAPTERS = frozenset({
    "crates/store-amazon",
    "crates/store-battlenet",
    "crates/store-emulation",
    "crates/store-epic",
    "crates/store-extension",
    "crates/store-gamejolt",
    "crates/store-gog",
    "crates/store-itch",
    "crates/store-launchers",
    "crates/store-psn",
    "crates/store-recomp",
    "crates/store-sideload",
    "crates/store-steam",
    "crates/store-xbox",
    "crates/store-zoom",
})
LAYER_4_SERVICES = frozenset({
    "crates/services",
    "crates/services-backups",
    "crates/services-discover",
    "crates/services-emulation",
    "crates/services-hardware",
    "crates/services-media-tuning",
    "crates/services-metadata",
    "crates/services-mods",
    "crates/services-prefixes",
    "crates/services-userdata",
    "crates/services-web-downloads",
})
LAYER_5_UI_KIT = frozenset({"crates/ui-kit"})
LAYER_5_UI = frozenset({
    "crates/ui",
    "crates/ui-studio",
    "crates/ui-widgets",
    "crates/ui-desktop",
    "crates/ui-dialogs",
    "crates/settings-registry",
    "crates/prefix-ui",
})
LAYER_5_UI_BP = frozenset({"crates/ui-bigpicture"})
ALLOWED_UI_BP_CONSUMERS = frozenset({
    "crates/feature-bigpicture",
    "crates/feature-bp-overlay",
    "crates/feature-bp-tuning",
    "crates/feature-bp-store",
    "crates/irori",
})
LAYER_5_STANDALONE = frozenset({
    "crates/bnet-gamelogin",
    "crates/ext-host",
    "crates/session",
    "crates/sign-in",
})
ALLOWED_STANDALONE_WORKSPACE_DEPS: dict[str, frozenset[str]] = {
    "crates/ext-host": frozenset({"irori-helper-ipc"}),
}
LAYER_5_SHELL = frozenset({"crates/irori"})

# Pure UI primitives crate may only depend on `gpui-kit` at runtime/build time.
ALLOWED_UI_KIT_DEPS = frozenset({"gpui-kit"})

DBUS_ASYNC_IO_CRATES = frozenset({"zbus", "ashpd", "ksni"})
FORBIDDEN_IRORI_LINUX_DEPS = frozenset({"webkit2gtk", "webkit2gtk-sys", "gtk", "gtk-sys"})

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
    # Prevent generic sync-FS wrapper modules or blanket platform re-exports from
    # acting as an escape hatch for UI/feature crates.
    re.compile(r"\bfs_util::"),
    re.compile(r"\buse\s+[^;]*\bfs_util\b"),
    re.compile(r"\bpub\s+use\s+irori_platform\b"),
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
    services_pkgs = {pkgs[r] for r in pkgs if r in LAYER_4_SERVICES}
    ui_bp_pkgs = {pkgs[r] for r in pkgs if r in LAYER_5_UI_BP}
    standalone_pkgs = {pkgs[r] for r in pkgs if r in LAYER_5_STANDALONE}
    shell_pkgs = {pkgs[r] for r in pkgs if r in LAYER_5_SHELL}
    feature_pkgs = {pkgs[r] for r in feature_rels}
    ui_pkgs = {
        pkgs[r]
        for r in pkgs
        if r
        in LAYER_5_UI_KIT
        | LAYER_5_UI
        | LAYER_5_UI_BP
        | feature_rels
        | LAYER_5_STANDALONE
        | LAYER_5_SHELL
    }
    known_fixed = (
        LAYER_1_ZERO
        | LAYER_1_CORE_EXT
        | LAYER_1_DEPOT
        | LAYER_2_PROTOCOL
        | LAYER_3_DOMAIN
        | LAYER_4_STORE_ADAPTERS
        | LAYER_4_SERVICES
        | LAYER_5_UI_KIT
        | LAYER_5_UI
        | LAYER_5_UI_BP
        | LAYER_5_STANDALONE
        | LAYER_5_SHELL
    )

    for rel in sorted(pkgs):
        wd = deps_map.get(rel, set()) & active_pkgs
        if rel not in known_fixed and rel not in feature_rels:
            problems.append(
                f"{rel}/Cargo.toml: active crate is not assigned to a layer in .github/scripts/check_architecture.py"
            )
            continue
        if rel in LAYER_1_ZERO and wd:
            problems.append(
                f"{rel}/Cargo.toml: foundation crate must have zero workspace deps (found: {', '.join(sorted(wd))})"
            )
        elif rel in LAYER_1_CORE_EXT:
            bad = wd - {"irori-core"}
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: core foundation extension may only depend on irori-core (found: {', '.join(sorted(bad))})"
                )
        elif rel in LAYER_1_DEPOT:
            bad = wd - {"irori-core", "irori-core-io"}
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: depot may only depend on irori-core and irori-core-io (found: {', '.join(sorted(bad))})"
                )
        elif rel in LAYER_2_PROTOCOL:
            bad = wd & ({"irori-core", "irori-core-io", "irori-settings-schema"} | services_pkgs | domain_pkgs | store_pkgs | ui_pkgs)
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: protocol crate must not depend on core/domain/store/services/UI (found: {', '.join(sorted(bad))})"
                )
        elif rel in LAYER_3_DOMAIN:
            bad = wd & (services_pkgs | store_pkgs | ui_pkgs)
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: domain crate must not depend on store/services/UI (found: {', '.join(sorted(bad))})"
                )
        elif rel in LAYER_4_STORE_ADAPTERS:
            other_stores = {pkgs[r] for r in store_rels if r != rel}
            bad = wd & (other_stores | services_pkgs | ui_pkgs)
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: store adapter must not depend on other store-*/services/UI crates (found: {', '.join(sorted(bad))})"
                )
        elif rel in LAYER_4_SERVICES:
            bad = wd & (store_pkgs | ui_pkgs)
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: services facade must not depend on store-* or UI crates (found: {', '.join(sorted(bad))})"
                )
        elif rel in feature_rels:
            if rel == "crates/feature-bigpicture":
                bad_stores = wd & store_pkgs
                if bad_stores:
                    problems.append(
                        f"{rel}/Cargo.toml: irori-bigpicture must stay decoupled from store-* crates (found: {', '.join(sorted(bad_stores))})"
                    )
            other_features = {pkgs[r] for r in feature_rels if r != rel}
            bad = wd & other_features
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: feature crates must stay independent (found: {', '.join(sorted(bad))})"
                )
            if rel not in ALLOWED_UI_BP_CONSUMERS:
                bad_bp = wd & ui_bp_pkgs
                if bad_bp:
                    problems.append(
                        f"{rel}/Cargo.toml: only Big Picture crates and irori shell may depend on {', '.join(sorted(bad_bp))}"
                    )
        elif rel in LAYER_5_UI_BP:
            bad = wd & (store_pkgs | feature_pkgs | standalone_pkgs | shell_pkgs)
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: Big Picture UI foundation must not depend on store-*/feature-*/standalone/shell crates (found: {', '.join(sorted(bad))})"
                )
        elif rel in LAYER_5_UI:
            bad = wd & (store_pkgs | feature_pkgs | ui_bp_pkgs | standalone_pkgs | shell_pkgs)
            if bad:
                problems.append(
                    f"{rel}/Cargo.toml: shared UI bridge must not depend on store-*/feature-*/ui-bigpicture/standalone/shell crates (found: {', '.join(sorted(bad))})"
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
        elif rel in LAYER_5_STANDALONE:
            allowed_ws = ALLOWED_STANDALONE_WORKSPACE_DEPS.get(rel, frozenset())
            bad = wd - allowed_ws
            if bad:
                if not allowed_ws:
                    problems.append(
                        f"{rel}/Cargo.toml: standalone helper crate must have zero workspace deps (found: {', '.join(sorted(bad))})"
                    )
                else:
                    problems.append(
                        f"{rel}/Cargo.toml: standalone helper crate may only depend on {', '.join(sorted(allowed_ws))} (found: {', '.join(sorted(bad))})"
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


def discover_locale_crates(
    root: Path, excluded: set[str]
) -> list[tuple[str, Path]]:
    """Discover every active crate directory containing ``locales/en.json``."""
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return []
    found: list[tuple[str, Path]] = []
    for child in sorted(crates_dir.iterdir()):
        rel = f"crates/{child.name}"
        en_path = child / "locales" / "en.json"
        if rel in excluded or not child.is_dir() or not en_path.is_file():
            continue
        found.append((rel, en_path))
    return found


def check_orphan_i18n_keys(
    root: Path, excluded: set[str], problems: list[str]
) -> None:
    """Flag orphan keys and cross-crate duplicate keys across all ``crates/*/locales/en.json``."""
    present_catalogs = discover_locale_crates(root, excluded)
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

    seen_keys: dict[str, str] = {}
    for rel, en_path in present_catalogs:
        dup_in_file: list[str] = []

        def _no_dups(pairs: list[tuple[str, object]]) -> dict[str, object]:
            local_seen: set[str] = set()
            out: dict[str, object] = {}
            for k, v in pairs:
                if k in local_seen and k not in dup_in_file:
                    dup_in_file.append(k)
                local_seen.add(k)
                out[k] = v
            return out

        try:
            catalog = json.loads(
                en_path.read_text(encoding="utf-8"), object_pairs_hook=_no_dups
            )
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{rel}/locales/en.json: failed to parse JSON ({exc})")
            continue
        for dup_key in sorted(dup_in_file):
            problems.append(
                f"{rel}/locales/en.json: duplicate localization key `{dup_key}` within the same file"
            )
        if not isinstance(catalog, dict):
            continue
        for key in sorted(catalog):
            prev_rel = seen_keys.get(key)
            if prev_rel is not None:
                problems.append(
                    f"{rel}/locales/en.json: duplicate localization key `{key}` already defined in {prev_rel}/locales/en.json"
                )
            else:
                seen_keys[key] = rel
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


def _collect_view_io(root: Path) -> dict[str, int]:
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return {}
    observed: dict[str, int] = {}
    for child in sorted(crates_dir.iterdir()):
        if not child.is_dir():
            continue
        if child.name not in ("ui", "ui-kit", "ui-desktop", "ui-dialogs", "ui-bigpicture", "ui-studio", "ui-widgets") and not child.name.startswith("feature-"):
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
    return observed


def check_view_io_ratchet(root: Path, problems: list[str]) -> None:
    """Forbid ``std::fs::``, ``Command::new``, or ``reqwest::`` in UI and feature crates."""
    baseline_path = root / VIEW_IO_BASELINE_REL
    if baseline_path.exists():
        problems.append(
            f"{VIEW_IO_BASELINE_REL}: view IO baseline was retired at 0; remove this file instead of grandfathering UI/feature IO"
        )

    if not (root / "crates").is_dir():
        return

    observed = _collect_view_io(root)
    for rel, hits in sorted(observed.items()):
        problems.append(
            f"{rel}: introduces {hits} direct std::fs/Command/reqwest call(s) in a UI/feature crate; move IO into crates/core-io, crates/platform, crates/runtime, or async tokio::fs via irori_ui::run"
        )


CFG_TEST_ATTR_RE = re.compile(
    r"^cfg\s*\(\s*(?:test\s*\)|(?:all|any)\s*\(.*\btest\b)", re.S
)
NOT_TEST_RE = re.compile(r"\bnot\s*\(\s*test\s*\)")
SUPPRESSION_HEAD_RE = re.compile(r"^(?:allow|expect)\s*\(")
CFG_ATTR_HEAD_RE = re.compile(r"^cfg_attr\s*\(")


def _strip_comments_and_strings(src: str, *, keep_literal: re.Pattern[str] | None = None) -> str:
    """Mask Rust comments and literals. Optionally retain exact simple strings, e.g. screen IDs."""
    out: list[str] = []
    i = 0
    n = len(src)
    while i < n:
        ch = src[i]
        if ch == "/" and i + 1 < n and src[i + 1] == "/":
            end = src.find("\n", i + 2)
            i = n if end == -1 else end
            continue
        if ch == "/" and i + 1 < n and src[i + 1] == "*":
            depth = 1
            i += 2
            while i < n and depth > 0:
                if src[i] == "/" and i + 1 < n and src[i + 1] == "*":
                    depth += 1
                    i += 2
                elif src[i] == "*" and i + 1 < n and src[i + 1] == "/":
                    depth -= 1
                    i += 2
                else:
                    if src[i] == "\n":
                        out.append("\n")
                    i += 1
            out.append(" ")
            continue
        if ch in ("r", "b", "c") and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            j = i + 1 if ch in ("b", "c") and i + 1 < n and src[i + 1] == "r" else i
            if src[j] == "r":
                k = j + 1
                while k < n and src[k] == "#":
                    k += 1
                if k < n and src[k] == '"':
                    hashes = k - (j + 1)
                    end_pat = '"' + ("#" * hashes)
                    pos = src.find(end_pat, k + 1)
                    end = n if pos == -1 else pos + len(end_pat)
                    out.append('"' + ("\n" * src[i:end].count("\n")) + '"')
                    i = end
                    continue
        if ch == '"':
            j = i + 1
            while j < n:
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == '"':
                    j += 1
                    break
                j += 1
            if keep_literal is not None and keep_literal.fullmatch(src, i, j):
                out.append(src[i:j])
            else:
                out.append('"' + ("\n" * src[i:j].count("\n")) + '"')
            i = j
            continue
        if ch == "'" and i + 1 < n:
            if src[i + 1] == "\\":
                j = i + 2
                while j < n and src[j] not in ("'", "\n"):
                    j += 1
                if j < n and src[j] == "'":
                    out.append("' '")
                    i = j + 1
                    continue
            elif i + 2 < n and src[i + 2] == "'":
                out.append("' '")
                i = i + 3
                continue
        out.append(ch)
        i += 1
    return "".join(out)


def _is_test_cfg(inner: str) -> bool:
    s = inner.strip()
    if NOT_TEST_RE.search(s):
        return False
    return bool(CFG_TEST_ATTR_RE.match(s))


def _is_prod_suppression_attr(inner: str) -> bool:
    s = inner.strip()
    if SUPPRESSION_HEAD_RE.match(s):
        return True
    if not CFG_ATTR_HEAD_RE.match(s):
        return False
    p = s.find("(") + 1
    depth = 0
    first_comma = -1
    parts_starts: list[int] = []
    while p < len(s):
        c = s[p]
        if c == "(":
            depth += 1
        elif c == ")":
            if depth == 0:
                break
            depth -= 1
        elif c == "," and depth == 0:
            if first_comma == -1:
                first_comma = p
            parts_starts.append(p + 1)
        p += 1
    if first_comma == -1:
        return False
    cond = s[s.find("(") + 1 : first_comma].strip()
    if _is_test_cfg(f"cfg({cond})"):
        return False
    return any(SUPPRESSION_HEAD_RE.match(s[idx:].strip()) for idx in parts_starts)


def _count_prod_lint_suppressions(rs_file: Path) -> int:
    """Count ``allow``/``expect`` attributes on production items in ``rs_file``."""
    try:
        raw = rs_file.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return 0
    if ("#[" not in raw and "#![" not in raw) or not re.search(r"\b(?:allow|expect)\s*\(", raw):
        return 0
    cleaned = _strip_comments_and_strings(raw)
    n = len(cleaned)
    i = 0
    count = 0
    pending_outer: list[str] = []
    while i < n:
        ch = cleaned[i]
        if ch.isspace():
            i += 1
            continue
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
                if _is_prod_suppression_attr(inner):
                    count += 1
            else:
                pending_outer.append(inner)
            i = j
            continue
        if pending_outer:
            is_test_item = any(_is_test_cfg(a) for a in pending_outer)
            if not is_test_item:
                count += sum(1 for a in pending_outer if _is_prod_suppression_attr(a))
                pending_outer = []
            else:
                pending_outer = []
                brace_depth = 0
                paren_depth = 0
                while i < n:
                    c = cleaned[i]
                    if c == "(":
                        paren_depth += 1
                    elif c == ")":
                        paren_depth = max(0, paren_depth - 1)
                    elif c == "{":
                        brace_depth += 1
                    elif c == "}":
                        brace_depth -= 1
                        if brace_depth <= 0:
                            i += 1
                            break
                    elif c == ";" and brace_depth == 0 and paren_depth == 0:
                        i += 1
                        break
                    i += 1
                continue
        i += 1
    if pending_outer and not any(_is_test_cfg(a) for a in pending_outer):
        count += sum(1 for a in pending_outer if _is_prod_suppression_attr(a))
    return count


def _collect_lint_suppressions(root: Path, excluded: set[str]) -> dict[str, int]:
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return {}
    observed: dict[str, int] = {}
    for child in sorted(crates_dir.iterdir()):
        rel_crate = f"crates/{child.name}"
        src_dir = child / "src"
        if rel_crate in excluded or not src_dir.is_dir():
            continue
        for rs_file in sorted(src_dir.rglob("*.rs")):
            rel = rs_file.relative_to(root).as_posix()
            if _is_test_path(rel):
                continue
            hits = _count_prod_lint_suppressions(rs_file)
            if hits > 0:
                observed[rel] = hits
    return observed


def check_lint_suppression_ratchet(
    root: Path, excluded: set[str], problems: list[str]
) -> None:
    """Block new ``#[allow(...)]`` / ``#[expect(...)]`` attributes in active production code."""
    baseline_path = root / LINT_SUPPRESSIONS_BASELINE_REL
    baseline: dict[str, int] = {}
    if baseline_path.is_file():
        try:
            raw = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{LINT_SUPPRESSIONS_BASELINE_REL}: failed to parse JSON ({exc})")
            return
        if isinstance(raw, dict):
            baseline = {str(k): int(v) for k, v in raw.items()}

    if not (root / "crates").is_dir():
        return

    observed = _collect_lint_suppressions(root, excluded)

    for rel, hits in sorted(observed.items()):
        limit = baseline.get(rel, 0)
        if hits > limit:
            if limit == 0:
                problems.append(
                    f"{rel}: introduces {hits} production #[allow]/#[expect] attribute(s); fix the lint instead of suppressing it, or update {LINT_SUPPRESSIONS_BASELINE_REL} with justification"
                )
            else:
                problems.append(
                    f"{rel}: {hits} production #[allow]/#[expect] attribute(s) exceeds baseline {limit} in {LINT_SUPPRESSIONS_BASELINE_REL}"
                )

    for rel, limit in sorted(baseline.items()):
        obs = observed.get(rel, 0)
        if not (root / rel).is_file():
            problems.append(
                f"{LINT_SUPPRESSIONS_BASELINE_REL}: `{rel}` no longer exists; remove it from the baseline via `{UPDATE_BASELINES_HINT}`"
            )
        elif obs == 0:
            problems.append(
                f"{LINT_SUPPRESSIONS_BASELINE_REL}: `{rel}` now has 0 production #[allow]/#[expect] attributes (baseline {limit}); remove it from the baseline via `{UPDATE_BASELINES_HINT}`"
            )
        elif obs < limit:
            problems.append(
                f"{LINT_SUPPRESSIONS_BASELINE_REL}: `{rel}` dropped to {obs} production #[allow]/#[expect] attribute(s) (baseline {limit}); tighten the baseline via `{UPDATE_BASELINES_HINT}`"
            )


FN_DECL_RE = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)\b")
SILENT_DISCARD_RE = re.compile(r"\blet\s+_\s*=")
SERVICES_PUB_FN_RE = re.compile(r"^\s*pub\s+(?:async\s+)?fn\s+", re.M)
MIMALLOC_VERSION_RE = re.compile(r"`libmimalloc-sys`\s+([0-9]+\.[0-9]+\.[0-9]+)")


def _strip_test_items(cleaned: str) -> str:
    """Replace ``#[cfg(test)]`` items with matching newlines, preserving line numbers."""
    n = len(cleaned)
    i = 0
    out: list[str] = []
    pending_outer: list[str] = []
    pending_start = -1
    while i < n:
        ch = cleaned[i]
        if ch.isspace():
            if not pending_outer:
                out.append(ch)
            i += 1
            continue
        if ch == "#" and i + 1 < n and cleaned[i + 1] == "[":
            if not pending_outer:
                pending_start = i
            start = i + 2
            depth = 1
            j = start
            while j < n and depth > 0:
                if cleaned[j] == "[":
                    depth += 1
                elif cleaned[j] == "]":
                    depth -= 1
                j += 1
            pending_outer.append(cleaned[start : j - 1])
            i = j
            continue
        if pending_outer:
            is_test_item = any(_is_test_cfg(a) for a in pending_outer)
            if not is_test_item:
                out.append(cleaned[pending_start:i])
                pending_outer = []
                pending_start = -1
            else:
                item_start = pending_start
                pending_outer = []
                pending_start = -1
                brace_depth = 0
                paren_depth = 0
                while i < n:
                    c = cleaned[i]
                    if c == "(":
                        paren_depth += 1
                    elif c == ")":
                        paren_depth = max(0, paren_depth - 1)
                    elif c == "{":
                        brace_depth += 1
                    elif c == "}":
                        brace_depth -= 1
                        if brace_depth <= 0:
                            i += 1
                            break
                    elif c == ";" and brace_depth == 0 and paren_depth == 0:
                        i += 1
                        break
                    i += 1
                out.append("\n" * cleaned[item_start:i].count("\n"))
                continue
        out.append(ch)
        i += 1
    if pending_outer:
        if any(_is_test_cfg(a) for a in pending_outer):
            out.append("\n" * cleaned[pending_start:].count("\n"))
        else:
            out.append(cleaned[pending_start:])
    return "".join(out)


def _prod_source(rs_file: Path) -> str:
    try:
        raw = rs_file.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""
    return _strip_test_items(_strip_comments_and_strings(raw))


def _measure_prod_large_fns(rs_file: Path, ceiling: int = LARGE_FN_CEILING) -> list[tuple[str, int]]:
    """Return ``(fn_name, line_count)`` for every production function body exceeding ``ceiling``."""
    prod = _prod_source(rs_file)
    if not prod or "fn " not in prod:
        return []
    n = len(prod)
    results: list[tuple[str, int]] = []
    for match in FN_DECL_RE.finditer(prod):
        name = match.group(1)
        fn_start = match.start()
        j = match.end()
        paren_depth = 0
        bracket_depth = 0
        seen_paren = False
        body_open = -1
        while j < n:
            c = prod[j]
            if c == "(":
                paren_depth += 1
                seen_paren = True
            elif c == ")":
                paren_depth = max(0, paren_depth - 1)
            elif c == "[":
                bracket_depth += 1
            elif c == "]":
                bracket_depth = max(0, bracket_depth - 1)
            elif c == "{" and paren_depth == 0 and bracket_depth == 0:
                if seen_paren:
                    body_open = j
                break
            elif c == ";" and paren_depth == 0 and bracket_depth == 0:
                break
            j += 1
        if body_open == -1:
            continue
        depth = 1
        k = body_open + 1
        while k < n and depth > 0:
            c = prod[k]
            if c == "{":
                depth += 1
            elif c == "}":
                depth -= 1
            k += 1
        if depth != 0:
            continue
        line_count = prod[fn_start:k].count("\n") + 1
        if line_count > ceiling:
            results.append((name, line_count))
    return results


def _collect_feature_store_deps(
    pkgs: dict[str, str], deps_map: dict[str, set[str]]
) -> dict[str, list[str]]:
    store_pkgs = {pkgs[r] for r in pkgs if r.startswith("crates/store-")}
    protocol_pkgs = {pkgs[r] for r in pkgs if r in LAYER_2_PROTOCOL}
    observed: dict[str, list[str]] = {}
    for rel in sorted(pkgs):
        if not rel.startswith("crates/feature-"):
            continue
        # `crates/feature-bigpicture` is already hard-blocked from `store-*` in `check_five_layer_dag`.
        targets = protocol_pkgs if rel == "crates/feature-bigpicture" else (store_pkgs | protocol_pkgs)
        hits = sorted(deps_map.get(rel, set()) & targets)
        if hits:
            observed[rel] = hits
    return observed


def check_feature_store_deps_ratchet(
    pkgs: dict[str, str],
    deps_map: dict[str, set[str]],
    root: Path,
    problems: list[str],
) -> None:
    """Enforce zero ``crates/feature-*`` dependencies on ``crates/store-*`` or protocol crates."""
    baseline_path = root / FEATURE_STORE_DEPS_BASELINE_REL
    if baseline_path.is_file():
        try:
            raw = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{FEATURE_STORE_DEPS_BASELINE_REL}: failed to parse JSON ({exc})")
            return
        if isinstance(raw, dict) and raw:
            for rel in sorted(raw):
                problems.append(
                    f"{FEATURE_STORE_DEPS_BASELINE_REL}: feature-to-store/protocol baseline must stay empty ({{}}); remove `{rel}`"
                )

    observed = _collect_feature_store_deps(pkgs, deps_map)
    for rel, deps in sorted(observed.items()):
        problems.append(
            f"{rel}/Cargo.toml: introduces feature-to-store/protocol dependency ({', '.join(deps)}); route through irori_ui::store_ports or irori-services instead"
        )


def _collect_large_fns(root: Path, excluded: set[str], ceiling: int = LARGE_FN_CEILING) -> dict[str, int]:
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return {}
    observed: dict[str, int] = {}
    for child in sorted(crates_dir.iterdir()):
        rel_crate = f"crates/{child.name}"
        src_dir = child / "src"
        if rel_crate in excluded or not src_dir.is_dir():
            continue
        for rs_file in sorted(src_dir.rglob("*.rs")):
            rel = rs_file.relative_to(root).as_posix()
            if _is_test_path(rel):
                continue
            hits = _measure_prod_large_fns(rs_file, ceiling=ceiling)
            if not hits:
                continue
            seen_names: dict[str, int] = {}
            for name, lines in hits:
                count = seen_names.get(name, 0) + 1
                seen_names[name] = count
                key = f"{rel}::{name}" if count == 1 else f"{rel}::{name}#{count}"
                observed[key] = lines
    return observed


def check_large_fn_ratchet(
    root: Path, excluded: set[str], problems: list[str]
) -> None:
    """Block new production functions over ``LARGE_FN_CEILING`` lines and growth of grandfathered ones."""
    baseline_path = root / LARGE_FN_BASELINE_REL
    baseline: dict[str, int] = {}
    if baseline_path.is_file():
        try:
            raw = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{LARGE_FN_BASELINE_REL}: failed to parse JSON ({exc})")
            return
        if isinstance(raw, dict):
            baseline = {str(k): int(v) for k, v in raw.items()}

    observed = _collect_large_fns(root, excluded)
    for key, lines in sorted(observed.items()):
        limit = baseline.get(key)
        if limit is None:
            problems.append(
                f"{key}: production function is {lines} lines (limit {LARGE_FN_CEILING}); split into smaller helpers"
            )
        elif lines > limit:
            problems.append(
                f"{key}: production function grew to {lines} lines (baseline {limit} in {LARGE_FN_BASELINE_REL})"
            )

    for key, limit in sorted(baseline.items()):
        rel = key.split("::", 1)[0]
        if not (root / rel).is_file():
            problems.append(
                f"{LARGE_FN_BASELINE_REL}: `{key}` no longer exists; remove it from the baseline"
            )
        elif key not in observed:
            problems.append(
                f"{LARGE_FN_BASELINE_REL}: `{key}` is now <= {LARGE_FN_CEILING} lines or removed (baseline {limit}); remove it from the baseline"
            )


def _collect_silent_discards(root: Path, excluded: set[str]) -> dict[str, int]:
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return {}
    observed: dict[str, int] = {}
    for child in sorted(crates_dir.iterdir()):
        rel_crate = f"crates/{child.name}"
        src_dir = child / "src"
        if rel_crate in excluded or not src_dir.is_dir():
            continue
        for rs_file in sorted(src_dir.rglob("*.rs")):
            rel = rs_file.relative_to(root).as_posix()
            if _is_test_path(rel):
                continue
            prod = _prod_source(rs_file)
            hits = len(SILENT_DISCARD_RE.findall(prod))
            if hits > 0:
                observed[rel] = hits
    return observed


def check_silent_discard_ratchet(
    root: Path, excluded: set[str], problems: list[str]
) -> None:
    """Block new ``let _ =`` silent discards in active production code."""
    baseline_path = root / SILENT_DISCARD_BASELINE_REL
    baseline: dict[str, int] = {}
    if baseline_path.is_file():
        try:
            raw = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{SILENT_DISCARD_BASELINE_REL}: failed to parse JSON ({exc})")
            return
        if isinstance(raw, dict):
            baseline = {str(k): int(v) for k, v in raw.items()}

    observed = _collect_silent_discards(root, excluded)
    for rel, hits in sorted(observed.items()):
        limit = baseline.get(rel, 0)
        if hits > limit:
            if limit == 0:
                problems.append(
                    f"{rel}: introduces {hits} production `let _ =` silent discard(s); handle or log with `tracing::warn!`/`tracing::debug!`"
                )
            else:
                problems.append(
                    f"{rel}: {hits} production `let _ =` silent discard(s) exceeds baseline {limit} in {SILENT_DISCARD_BASELINE_REL}"
                )

    for rel, limit in sorted(baseline.items()):
        obs = observed.get(rel, 0)
        if not (root / rel).is_file():
            problems.append(
                f"{SILENT_DISCARD_BASELINE_REL}: `{rel}` no longer exists; remove it from the baseline via `{UPDATE_BASELINES_HINT}`"
            )
        elif obs == 0:
            problems.append(
                f"{SILENT_DISCARD_BASELINE_REL}: `{rel}` now has 0 production `let _ =` discards (baseline {limit}); remove it from the baseline via `{UPDATE_BASELINES_HINT}`"
            )
        elif obs < limit:
            problems.append(
                f"{SILENT_DISCARD_BASELINE_REL}: `{rel}` dropped to {obs} production `let _ =` discard(s) (baseline {limit}); tighten the baseline via `{UPDATE_BASELINES_HINT}`"
            )


def _collect_crate_loc(
    root: Path, excluded: set[str], ceiling: int = CRATE_LOC_CEILING
) -> dict[str, int]:
    """Return ``rel_crate -> prod_loc`` for active crates exceeding ``ceiling``."""
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return {}
    observed: dict[str, int] = {}
    for child in sorted(crates_dir.iterdir()):
        rel_crate = f"crates/{child.name}"
        src_dir = child / "src"
        if rel_crate in excluded or not src_dir.is_dir():
            continue
        total = 0
        for rs_file in sorted(src_dir.rglob("*.rs")):
            rel = rs_file.relative_to(root).as_posix()
            if _is_test_path(rel):
                continue
            try:
                total += len(rs_file.read_text(encoding="utf-8", errors="replace").splitlines())
            except OSError:
                continue
        if total > ceiling:
            observed[rel_crate] = total
    return observed


def _record_slack(
    message: str,
    problems: list[str],
    notices: list[str] | None,
) -> None:
    """Emit slack notices on pull_request without failing concurrent PRs on baseline edits."""
    if os.environ.get("GITHUB_EVENT_NAME") == "pull_request":
        if notices is not None:
            notices.append(message)
        return
    problems.append(message)


def check_crate_loc_ratchet(
    root: Path,
    excluded: set[str],
    problems: list[str],
    notices: list[str] | None = None,
) -> None:
    """Block new crates over ``CRATE_LOC_CEILING`` production lines and growth of grandfathered ones."""
    baseline_path = root / CRATE_LOC_BASELINE_REL
    baseline: dict[str, int] = {}
    if baseline_path.is_file():
        try:
            raw = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{CRATE_LOC_BASELINE_REL}: failed to parse JSON ({exc})")
            return
        if isinstance(raw, dict):
            baseline = {str(k): int(v) for k, v in raw.items()}

    observed = _collect_crate_loc(root, excluded)
    for rel_crate, lines in sorted(observed.items()):
        limit = baseline.get(rel_crate)
        if limit is None:
            problems.append(
                f"{rel_crate}: production crate is {lines} lines (limit {CRATE_LOC_CEILING}); "
                "move optional integrations to an extension (irori-ext-host), deduplicate into shared "
                "lower-layer primitives or simplify first, and only split a new isolated leaf crate as a last resort"
            )
        elif lines > limit:
            problems.append(
                f"{rel_crate}: production crate grew to {lines} lines (baseline {limit} in {CRATE_LOC_BASELINE_REL})"
            )

    for rel_crate, limit in sorted(baseline.items()):
        obs = observed.get(rel_crate)
        if not (root / rel_crate / "src").is_dir():
            problems.append(
                f"{CRATE_LOC_BASELINE_REL}: `{rel_crate}` no longer exists; remove it from the baseline via `{UPDATE_BASELINES_HINT}`"
            )
        elif obs is None:
            problems.append(
                f"{CRATE_LOC_BASELINE_REL}: `{rel_crate}` is now <= {CRATE_LOC_CEILING} lines (baseline {limit}); remove it from the baseline via `{UPDATE_BASELINES_HINT}`"
            )
        elif limit > 0 and (limit - obs) > limit * STRICT_RATIO_SLACK:
            _record_slack(
                f"{CRATE_LOC_BASELINE_REL}: `{rel_crate}` dropped by more than 5% to {obs} lines (baseline {limit}); tighten the baseline via `{UPDATE_BASELINES_HINT}`",
                problems,
                notices,
            )


def _collect_services_api(root: Path) -> dict[str, int]:
    """Count production ``pub (async )?fn`` items in ``crates/services/src/``."""
    src_dir = root / "crates" / "services" / "src"
    if not src_dir.is_dir():
        return {}
    total = 0
    for rs_file in sorted(src_dir.rglob("*.rs")):
        rel = rs_file.relative_to(root).as_posix()
        if _is_test_path(rel):
            continue
        prod = _prod_source(rs_file)
        total += len(SERVICES_PUB_FN_RE.findall(prod))
    return {"crates/services": total} if total > 0 else {}


def check_services_api_ratchet(
    root: Path,
    problems: list[str],
    notices: list[str] | None = None,
) -> None:
    """Ratchet the public function surface of ``crates/services/src/`` downward."""
    baseline_path = root / SERVICES_API_BASELINE_REL
    if not baseline_path.is_file():
        return
    try:
        raw = json.loads(baseline_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        problems.append(f"{SERVICES_API_BASELINE_REL}: failed to parse JSON ({exc})")
        return
    if not isinstance(raw, dict):
        return
    baseline = {str(k): int(v) for k, v in raw.items()}

    observed = _collect_services_api(root)
    for rel_crate, count in sorted(observed.items()):
        limit = baseline.get(rel_crate, 0)
        if count > limit:
            problems.append(
                f"{rel_crate}: {count} production `pub fn` items exceeds baseline {limit} in {SERVICES_API_BASELINE_REL}; extract or keep helpers crate-private"
            )

    for rel_crate, limit in sorted(baseline.items()):
        obs = observed.get(rel_crate, 0)
        if not (root / rel_crate / "src").is_dir():
            problems.append(
                f"{SERVICES_API_BASELINE_REL}: `{rel_crate}` no longer exists; remove it from the baseline via `{UPDATE_BASELINES_HINT}`"
            )
        elif obs == 0:
            problems.append(
                f"{SERVICES_API_BASELINE_REL}: `{rel_crate}` now has 0 production `pub fn` items (baseline {limit}); remove it from the baseline via `{UPDATE_BASELINES_HINT}`"
            )
        elif limit > 0 and (limit - obs) > limit * STRICT_RATIO_SLACK:
            _record_slack(
                f"{SERVICES_API_BASELINE_REL}: `{rel_crate}` dropped by more than 5% to {obs} `pub fn` items (baseline {limit}); tighten the baseline via `{UPDATE_BASELINES_HINT}`",
                problems,
                notices,
            )


def _compute_coupling(
    pkgs: dict[str, str], deps_map: dict[str, set[str]]
) -> tuple[dict[str, set[str]], dict[str, set[str]]]:
    """Return ``(fan_in_map, fan_out_map)`` of active crate directory relations."""
    active_pkgs = set(pkgs.values())
    pkg_to_rel = {pkg: rel for rel, pkg in pkgs.items()}
    fan_in: dict[str, set[str]] = {rel: set() for rel in pkgs}
    fan_out: dict[str, set[str]] = {rel: set() for rel in pkgs}
    for rel, deps in deps_map.items():
        for dep in deps & active_pkgs:
            if dep != pkgs[rel]:
                dep_rel = pkg_to_rel[dep]
                fan_out[rel].add(dep_rel)
                fan_in[dep_rel].add(rel)
    return fan_in, fan_out


def check_hub_coupling_ratchet(
    pkgs: dict[str, str],
    deps_map: dict[str, set[str]],
    root: Path,
    problems: list[str],
    notices: list[str] | None = None,
) -> None:
    """Enforce Hub Fan-In/Fan-Out budgets and leaf isolation caps."""
    if not pkgs:
        return
    fan_in, fan_out = _compute_coupling(pkgs, deps_map)

    baseline_path = root / HUB_COUPLING_BASELINE_REL
    base_in: dict[str, int] = {}
    base_out: dict[str, int] = {}
    if baseline_path.is_file():
        try:
            raw = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{HUB_COUPLING_BASELINE_REL}: failed to parse JSON ({exc})")
            return
        if isinstance(raw, dict):
            if isinstance(raw.get("fan_in"), dict):
                base_in = {str(k): int(v) for k, v in raw["fan_in"].items()}
            if isinstance(raw.get("fan_out"), dict):
                base_out = {str(k): int(v) for k, v in raw["fan_out"].items()}

    # 1. Leaf isolation invariants for feature-* and store-*.
    for rel in sorted(pkgs):
        if rel.startswith("crates/feature-"):
            non_shell_in = sorted(fan_in[rel] - LAYER_5_SHELL)
            if non_shell_in:
                problems.append(
                    f"{rel}/Cargo.toml: leaf feature crate must have 0 non-shell Fan-In (depended on by: {', '.join(non_shell_in)})"
                )
            fo_count = len(fan_out[rel])
            fo_limit = base_out.get(rel, FEATURE_LEAF_MAX_FAN_OUT)
            if fo_count > fo_limit:
                problems.append(
                    f"{rel}/Cargo.toml: feature crate Fan-Out is {fo_count} (limit {fo_limit}); "
                    "route through narrow UI/service facades instead of widening leaf coupling"
                )
        elif rel.startswith("crates/store-"):
            non_shell_in = sorted(fan_in[rel] - LAYER_5_SHELL)
            if non_shell_in or len(fan_in[rel]) > STORE_LEAF_MAX_FAN_IN:
                problems.append(
                    f"{rel}/Cargo.toml: store adapter Fan-In must be <= {STORE_LEAF_MAX_FAN_IN} (only crates/irori; found: {', '.join(sorted(fan_in[rel]))})"
                )

    # 2. Ratcheted Hub Fan-In / Fan-Out ceilings.
    for rel, limit in sorted(base_in.items()):
        if rel not in pkgs:
            problems.append(
                f"{HUB_COUPLING_BASELINE_REL}: `{rel}` no longer exists; remove it via `{UPDATE_BASELINES_HINT}`"
            )
            continue
        obs = len(fan_in[rel])
        if obs > limit:
            problems.append(
                f"{rel}: Hub Fan-In grew to {obs} (baseline {limit} in {HUB_COUPLING_BASELINE_REL}); "
                "avoid expanding Hub blast radius"
            )
        elif limit > 0 and (limit - obs) > limit * STRICT_RATIO_SLACK:
            _record_slack(
                f"{HUB_COUPLING_BASELINE_REL}: `{rel}` Fan-In dropped by more than 5% to {obs} (baseline {limit}); tighten via `{UPDATE_BASELINES_HINT}`",
                problems,
                notices,
            )

    for rel, limit in sorted(base_out.items()):
        if rel not in pkgs:
            problems.append(
                f"{HUB_COUPLING_BASELINE_REL}: `{rel}` no longer exists; remove it via `{UPDATE_BASELINES_HINT}`"
            )
            continue
        obs = len(fan_out[rel])
        if obs > limit:
            problems.append(
                f"{rel}: Hub/leaf Fan-Out grew to {obs} (baseline {limit} in {HUB_COUPLING_BASELINE_REL}); "
                "avoid expanding Fan-Out coupling"
            )
        elif rel.startswith("crates/feature-") and obs <= FEATURE_LEAF_MAX_FAN_OUT:
            problems.append(
                f"{HUB_COUPLING_BASELINE_REL}: `{rel}` Fan-Out is now {obs} (<= {FEATURE_LEAF_MAX_FAN_OUT}); remove it via `{UPDATE_BASELINES_HINT}`"
            )
        elif limit > 0 and (limit - obs) > limit * STRICT_RATIO_SLACK:
            _record_slack(
                f"{HUB_COUPLING_BASELINE_REL}: `{rel}` Fan-Out dropped by more than 5% to {obs} (baseline {limit}); tighten via `{UPDATE_BASELINES_HINT}`",
                problems,
                notices,
            )


def _collect_hub_api(root: Path) -> dict[str, int]:
    """Count production public API items (fn/struct/enum/trait/type) in ``crates/core`` and ``crates/ui``."""
    observed: dict[str, int] = {}
    for rel_crate in HUB_API_CRATES:
        src_dir = root / rel_crate / "src"
        if not src_dir.is_dir():
            continue
        total = 0
        for rs_file in sorted(src_dir.rglob("*.rs")):
            rel = rs_file.relative_to(root).as_posix()
            if _is_test_path(rel):
                continue
            prod = _prod_source(rs_file)
            total += len(PUB_API_ITEM_RE.findall(prod))
        if total > 0:
            observed[rel_crate] = total
    return observed


def check_hub_api_ratchet(
    root: Path,
    problems: list[str],
    notices: list[str] | None = None,
) -> None:
    """Ratchet the public API surface of ``crates/core`` and ``crates/ui`` downward."""
    baseline_path = root / HUB_API_BASELINE_REL
    if not baseline_path.is_file():
        return
    try:
        raw = json.loads(baseline_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        problems.append(f"{HUB_API_BASELINE_REL}: failed to parse JSON ({exc})")
        return
    if not isinstance(raw, dict):
        return
    baseline = {str(k): int(v) for k, v in raw.items()}
    observed = _collect_hub_api(root)

    for rel_crate, count in sorted(observed.items()):
        limit = baseline.get(rel_crate)
        if limit is not None and count > limit:
            problems.append(
                f"{rel_crate}: {count} public API items exceeds baseline {limit} in {HUB_API_BASELINE_REL}; "
                "keep helpers crate-private or place domain types in dedicated crates"
            )

    for rel_crate, limit in sorted(baseline.items()):
        obs = observed.get(rel_crate, 0)
        if not (root / rel_crate / "src").is_dir():
            problems.append(
                f"{HUB_API_BASELINE_REL}: `{rel_crate}` no longer exists; remove it via `{UPDATE_BASELINES_HINT}`"
            )
        elif obs == 0:
            problems.append(
                f"{HUB_API_BASELINE_REL}: `{rel_crate}` now has 0 public API items (baseline {limit}); remove it via `{UPDATE_BASELINES_HINT}`"
            )
        elif limit > 0 and (limit - obs) > limit * STRICT_RATIO_SLACK:
            _record_slack(
                f"{HUB_API_BASELINE_REL}: `{rel_crate}` dropped by more than 5% to {obs} public API items (baseline {limit}); tighten via `{UPDATE_BASELINES_HINT}`",
                problems,
                notices,
            )


def _collect_integration_test_binaries(root: Path, excluded: set[str]) -> dict[str, int]:
    """Return ``rel_crate -> count`` for active crates with > 1 root ``tests/*.rs`` binary."""
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return {}
    observed: dict[str, int] = {}
    for child in sorted(crates_dir.iterdir()):
        rel_crate = f"crates/{child.name}"
        if rel_crate in excluded or not child.is_dir():
            continue
        tests_dir = child / "tests"
        if not tests_dir.is_dir():
            continue
        root_rs = [p for p in tests_dir.iterdir() if p.is_file() and p.suffix == ".rs"]
        if len(root_rs) > INTEGRATION_TESTS_CEILING:
            observed[rel_crate] = len(root_rs)
    return observed


def check_integration_test_binaries(
    root: Path,
    excluded: set[str],
    problems: list[str],
) -> None:
    """Enforce at most 1 root integration test binary (``tests/*.rs``) per active crate."""
    baseline_path = root / INTEGRATION_TESTS_BASELINE_REL
    baseline: dict[str, int] = {}
    if baseline_path.is_file():
        try:
            raw = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{INTEGRATION_TESTS_BASELINE_REL}: failed to parse JSON ({exc})")
            return
        if isinstance(raw, dict):
            baseline = {str(k): int(v) for k, v in raw.items()}

    observed = _collect_integration_test_binaries(root, excluded)
    for rel_crate, count in sorted(observed.items()):
        limit = baseline.get(rel_crate, INTEGRATION_TESTS_CEILING)
        if count > limit:
            problems.append(
                f"{rel_crate}/tests/: has {count} integration test binaries (limit {limit}); "
                "combine into a single harness file (`tests/integration.rs` + submodules under `tests/integration/`) to avoid extra 50-200 MB test executables"
            )

    for rel_crate, limit in sorted(baseline.items()):
        obs = observed.get(rel_crate, 0)
        if not (root / rel_crate).is_dir():
            problems.append(
                f"{INTEGRATION_TESTS_BASELINE_REL}: `{rel_crate}` no longer exists; remove it via `{UPDATE_BASELINES_HINT}`"
            )
        elif obs == 0:
            problems.append(
                f"{INTEGRATION_TESTS_BASELINE_REL}: `{rel_crate}` is now <= {INTEGRATION_TESTS_CEILING} integration test binary (baseline {limit}); remove it via `{UPDATE_BASELINES_HINT}`"
            )
        elif obs < limit:
            problems.append(
                f"{INTEGRATION_TESTS_BASELINE_REL}: `{rel_crate}` dropped to {obs} integration test binaries (baseline {limit}); tighten via `{UPDATE_BASELINES_HINT}`"
            )


def _iter_ui_prod_files(root: Path):
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return
    for child in sorted(crates_dir.iterdir()):
        if not child.is_dir():
            continue
        if child.name not in ("ui", "ui-kit", "ui-desktop", "ui-dialogs", "ui-bigpicture") and not child.name.startswith("feature-"):
            continue
        src_dir = child / "src"
        if not src_dir.is_dir():
            continue
        for rs_file in sorted(src_dir.rglob("*.rs")):
            rel = rs_file.relative_to(root).as_posix()
            if not _is_test_path(rel):
                yield rel, rs_file


def check_render_hotpath(root: Path, problems: list[str]) -> None:
    """Block expensive sorts, JSON/TOML parsing, and Regex compilation inside ``fn render(`` bodies."""
    for rel, rs_file in _iter_ui_prod_files(root):
        prod = _prod_source(rs_file)
        if not prod or "render" not in prod:
            continue
        n = len(prod)
        hits: set[str] = set()
        for match in RENDER_FN_RE.finditer(prod):
            j = match.end() - 1
            pd = 0
            bd = 0
            body_open = -1
            while j < n:
                ch = prod[j]
                if ch == "(":
                    pd += 1
                elif ch == ")":
                    pd = max(0, pd - 1)
                elif ch == "[":
                    bd += 1
                elif ch == "]":
                    bd = max(0, bd - 1)
                elif ch == "{" and pd == 0 and bd == 0:
                    body_open = j
                    break
                elif ch == ";" and pd == 0 and bd == 0:
                    break
                j += 1
            if body_open == -1:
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
            for label, pat in DISALLOWED_RENDER_HOTPATH_PATTERNS:
                if pat.search(body):
                    hits.add(label)
        if hits:
            problems.append(
                f"{rel}: expensive hot-path operation(s) inside `fn render(` ({', '.join(sorted(hits))}); "
                "precompute derived state in `cx.observe` on model revision changes or use `lazy_regex::lazy_regex!`"
            )


def _collect_ui_spawns(root: Path) -> dict[str, int]:
    observed: dict[str, int] = {}
    for rel, rs_file in _iter_ui_prod_files(root):
        prod = _prod_source(rs_file)
        if not prod:
            continue
        hits = sum(len(pat.findall(prod)) for pat in DISALLOWED_UI_SPAWN_PATTERNS)
        if hits > 0:
            observed[rel] = hits
    return observed


def check_ui_spawn_ratchet(root: Path, problems: list[str]) -> None:
    """Block unmanaged ``tokio::time::interval``, ``thread::spawn``, and ``tokio::spawn`` in UI/feature crates."""
    baseline_path = root / UI_SPAWN_BASELINE_REL
    baseline: dict[str, int] = {}
    if baseline_path.is_file():
        try:
            raw = json.loads(baseline_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            problems.append(f"{UI_SPAWN_BASELINE_REL}: failed to parse JSON ({exc})")
            return
        if isinstance(raw, dict):
            baseline = {str(k): int(v) for k, v in raw.items()}

    observed = _collect_ui_spawns(root)
    for rel, hits in sorted(observed.items()):
        limit = baseline.get(rel, 0)
        if hits > limit:
            problems.append(
                f"{rel}: {hits} unmanaged timer/spawn call(s) (`tokio::time::interval`, `thread::spawn`, or `tokio::spawn`) "
                f"exceeds baseline {limit}; dispatch cancellable async work via `irori_ui::run` instead"
            )

    for rel, limit in sorted(baseline.items()):
        obs = observed.get(rel, 0)
        if not (root / rel).is_file():
            problems.append(
                f"{UI_SPAWN_BASELINE_REL}: `{rel}` no longer exists; remove it via `{UPDATE_BASELINES_HINT}`"
            )
        elif obs == 0:
            problems.append(
                f"{UI_SPAWN_BASELINE_REL}: `{rel}` now has 0 unmanaged timer/spawn calls (baseline {limit}); remove it via `{UPDATE_BASELINES_HINT}`"
            )
        elif obs < limit:
            problems.append(
                f"{UI_SPAWN_BASELINE_REL}: `{rel}` dropped to {obs} unmanaged timer/spawn call(s) (baseline {limit}); tighten via `{UPDATE_BASELINES_HINT}`"
            )


def check_feature_workspace_deps(
    manifests: dict[str, dict],
    root_toml: dict,
    problems: list[str],
) -> None:
    """Require all production/build dependencies of ``crates/feature-*`` to come from ``[workspace.dependencies]``."""
    ws_deps = (root_toml or {}).get("workspace", {}).get("dependencies")
    if not isinstance(ws_deps, dict) or not ws_deps:
        return

    for rel, manifest in sorted(manifests.items()):
        if not rel.startswith("crates/feature-"):
            continue
        sections_to_check: list[tuple[str, dict]] = []
        for sec in ("dependencies", "build-dependencies"):
            tbl = manifest.get(sec)
            if isinstance(tbl, dict):
                sections_to_check.append((sec, tbl))
        for target_name, target_cfg in (manifest.get("target") or {}).items():
            if not isinstance(target_cfg, dict):
                continue
            for sec in ("dependencies", "build-dependencies"):
                tbl = target_cfg.get(sec)
                if isinstance(tbl, dict):
                    sections_to_check.append((f"target.{target_name}.{sec}", tbl))

        for sec_label, tbl in sections_to_check:
            for dep_key, spec in sorted(tbl.items()):
                uses_ws = isinstance(spec, dict) and spec.get("workspace") is True
                if not uses_ws:
                    problems.append(
                        f"{rel}/Cargo.toml: [{sec_label}] dependency `{dep_key}` must reference `[workspace.dependencies]` (`{dep_key}.workspace = true`)"
                    )
                elif dep_key not in ws_deps:
                    problems.append(
                        f"{rel}/Cargo.toml: [{sec_label}] dependency `{dep_key}` sets `workspace = true` but is missing from root `[workspace.dependencies]`"
                    )


def check_mimalloc_abi_version(root: Path, problems: list[str]) -> None:
    """Ensure ``Cargo.lock``'s ``libmimalloc-sys`` matches the version audited in ``allocator.rs``."""
    alloc_path = root / ALLOCATOR_REL
    lock_path = root / "Cargo.lock"
    if not alloc_path.is_file() or not lock_path.is_file():
        return
    try:
        alloc_text = alloc_path.read_text(encoding="utf-8", errors="replace")
    except OSError as exc:
        problems.append(f"{ALLOCATOR_REL}: failed to read ({exc})")
        return
    if "const MI_OPTION_" not in alloc_text:
        return

    try:
        lock_data = tomllib.loads(lock_path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        problems.append(f"Cargo.lock: failed to parse TOML ({exc})")
        return

    locked_versions = sorted(
        {
            str(pkg["version"])
            for pkg in (lock_data.get("package") or [])
            if isinstance(pkg, dict) and pkg.get("name") == "libmimalloc-sys" and "version" in pkg
        }
    )
    if len(locked_versions) != 1:
        problems.append(
            f"Cargo.lock: expected exactly 1 `libmimalloc-sys` version for {ALLOCATOR_REL} ABI audit (found: {', '.join(locked_versions) or 'none'})"
        )
        return
    locked_ver = locked_versions[0]

    audited = sorted(set(MIMALLOC_VERSION_RE.findall(alloc_text)))
    if not audited:
        problems.append(
            f"{ALLOCATOR_REL}: hardcodes `MI_OPTION_*` indices without documenting the audited `libmimalloc-sys` version"
        )
        return
    if audited != [locked_ver]:
        problems.append(
            f"{ALLOCATOR_REL}: `MI_OPTION_*` indices were audited against `libmimalloc-sys` {', '.join(audited)}, but Cargo.lock has {locked_ver}; re-verify enum indices in mimalloc.h and update {ALLOCATOR_REL}"
        )


def check_forbid_unsafe_crates(
    root: Path, pkgs: dict[str, str], problems: list[str]
) -> None:
    """Verify crates contracted in SECURITY.md/AGENTS.md declare `#![forbid(unsafe_code)]`."""
    for rel in sorted(FORBID_UNSAFE_CRATES):
        if rel not in pkgs:
            continue
        entrypoints = [
            p
            for p in (root / rel / "src" / "lib.rs", root / rel / "src" / "main.rs")
            if p.is_file()
        ]
        if not entrypoints:
            problems.append(
                f"{rel}: expected crate entrypoint (src/lib.rs or src/main.rs) declaring `#![forbid(unsafe_code)]`"
            )
            continue
        for entry in entrypoints:
            try:
                src = entry.read_text(encoding="utf-8", errors="replace")
            except OSError as exc:
                problems.append(f"{entry.relative_to(root).as_posix()}: failed to read ({exc})")
                continue
            top_level = _strip_comments_and_strings(src).split("{", 1)[0]
            if not FORBID_UNSAFE_RE.search(top_level):
                problems.append(
                    f"{entry.relative_to(root).as_posix()}: must declare `#![forbid(unsafe_code)]` per SECURITY.md and AGENTS.md"
                )


def _codeowners_rule_matches_crate(pattern: str, rel_crate: str) -> bool:
    """Return True when a non-fallback CODEOWNERS ``pattern`` matches ``rel_crate``."""
    norm = pattern.strip().replace("\\", "/")
    if not norm or norm in ("*", "/*", "**", "/**", "/crates", "/crates/", "/crates/*", "/crates/*/"):
        return False
    anchored = norm.startswith("/")
    stripped = norm.lstrip("/")
    dir_only = stripped.endswith("/")
    clean = stripped.rstrip("/")
    if not clean:
        return False
    # Check exact or glob match against `crates/<name>` (and subpath sample `crates/<name>/Cargo.toml`).
    if anchored:
        if fnmatch.fnmatchcase(rel_crate, clean):
            return True
        if dir_only and fnmatch.fnmatchcase(f"{rel_crate}/", f"{clean}/"):
            return True
        return False
    if fnmatch.fnmatchcase(rel_crate, clean):
        return True
    if "/" not in clean and fnmatch.fnmatchcase(rel_crate.split("/", 1)[-1], clean):
        return True
    return False


def check_codeowners_crate_coverage(
    root: Path, pkgs: dict[str, str], problems: list[str]
) -> None:
    """Ensure every active crate directory under ``crates/`` matches a non-fallback CODEOWNERS rule."""
    codeowners_path = root / CODEOWNERS_REL
    if not codeowners_path.is_file() or not pkgs:
        return
    try:
        lines = codeowners_path.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError as exc:
        problems.append(f"{CODEOWNERS_REL}: failed to read ({exc})")
        return

    patterns: list[str] = []
    for raw_line in lines:
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split()
        if len(parts) < 2:
            continue
        patterns.append(parts[0])

    for rel_crate in sorted(pkgs):
        if not any(_codeowners_rule_matches_crate(pat, rel_crate) for pat in patterns):
            problems.append(
                f"{CODEOWNERS_REL}: active crate `{rel_crate}/` has no ownership rule beyond the fallback `*`; add a crate or layer rule"
            )


def check_dev_only_workspace_features(
    pkgs: dict[str, str],
    manifests: dict[str, dict],
    root_toml: dict,
    problems: list[str],
) -> None:
    """Forbid Layers 1-4 and shared UI workspace crate features enabled only via dev-dependencies."""
    if not pkgs:
        return
    guarded_rels = (
        LAYER_1_ZERO
        | LAYER_1_CORE_EXT
        | LAYER_1_DEPOT
        | LAYER_2_PROTOCOL
        | LAYER_3_DOMAIN
        | LAYER_4_STORE_ADAPTERS
        | LAYER_4_SERVICES
        | LAYER_5_UI
    )
    pkg_to_rel = {pkg: rel for rel, pkg in pkgs.items()}
    ws_deps = (root_toml or {}).get("workspace", {}).get("dependencies", {}) or {}

    normal_enabled: dict[str, set[str]] = {}
    dev_enabled: list[tuple[str, str, list[str]]] = []

    for rel, manifest in sorted(manifests.items()):
        for sec, key, spec in _iter_dep_specs(manifest):
            pkg_name, _default_features, features = _resolve_dep_spec(key, spec, ws_deps)
            target_rel = pkg_to_rel.get(pkg_name)
            if target_rel is None or target_rel not in guarded_rels:
                continue
            if sec == "dev-dependencies":
                if features:
                    dev_enabled.append((rel, pkg_name, sorted(set(features))))
            else:
                if features:
                    normal_enabled.setdefault(pkg_name, set()).update(features)

    for rel, target_pkg, feats in dev_enabled:
        normal_feats = normal_enabled.get(target_pkg, set())
        dev_only = [f for f in feats if f not in normal_feats]
        if dev_only:
            problems.append(
                f"{rel}/Cargo.toml: dev-dependency `{target_pkg}` enables dev-only feature(s) {', '.join(dev_only)}; move test helpers to a dev-only crate or unconditional #[doc(hidden)] module to avoid workspace feature drift"
            )


def check_repo(root: Path, *, notices: list[str] | None = None) -> list[str]:
    problems: list[str] = []
    pkgs, deps_map, manifests, root_toml = _load_active_crates(root, problems)
    excluded = {
        Path(p).as_posix().rstrip("/")
        for p in root_toml.get("workspace", {}).get("exclude", [])
    }
    check_five_layer_dag(pkgs, deps_map, problems)
    check_dev_only_workspace_features(pkgs, manifests, root_toml, problems)
    check_linux_invariants(manifests, deps_map, problems, root_toml)
    check_orphan_i18n_keys(root, excluded, problems)
    check_view_io_ratchet(root, problems)
    check_render_hotpath(root, problems)
    check_ui_spawn_ratchet(root, problems)
    check_lint_suppression_ratchet(root, excluded, problems)
    check_feature_store_deps_ratchet(pkgs, deps_map, root, problems)
    check_feature_workspace_deps(manifests, root_toml, problems)
    check_large_fn_ratchet(root, excluded, problems)
    check_silent_discard_ratchet(root, excluded, problems)
    check_crate_loc_ratchet(root, excluded, problems, notices=notices)
    check_services_api_ratchet(root, problems, notices=notices)
    check_hub_coupling_ratchet(pkgs, deps_map, root, problems, notices=notices)
    check_hub_api_ratchet(root, problems, notices=notices)
    check_integration_test_binaries(root, excluded, problems)
    check_mimalloc_abi_version(root, problems)
    check_forbid_unsafe_crates(root, pkgs, problems)
    check_codeowners_crate_coverage(root, pkgs, problems)
    return problems


def _tighten_int_baseline(baseline_path: Path, observed: dict[str, int]) -> int:
    """Lower or remove existing integer baseline entries without ever raising or adding keys."""
    if not baseline_path.is_file():
        return 0
    try:
        original_text = baseline_path.read_text(encoding="utf-8")
        raw = json.loads(original_text)
        if not isinstance(raw, dict):
            return 0
        baseline = {str(k): int(v) for k, v in raw.items()}
    except (OSError, json.JSONDecodeError, ValueError, TypeError):
        return 0
    updated: dict[str, int] = {}
    changes = 0
    for key, limit in sorted(baseline.items()):
        obs = observed.get(key, 0)
        if obs <= 0:
            changes += 1
        elif obs < limit:
            updated[key] = obs
            changes += 1
        else:
            updated[key] = limit
    if changes > 0:
        rendered = json.dumps(updated, indent=2, sort_keys=True) + "\n"
        if rendered != original_text:
            baseline_path.write_text(rendered, encoding="utf-8")
    return changes


def _tighten_feature_store_baseline(
    baseline_path: Path,
    _pkgs: dict[str, str],
    _observed: dict[str, list[str]],
) -> int:
    """Clear any leftover entries so ``feature_store_deps_baseline.json`` stays ``{}``."""
    if not baseline_path.is_file():
        return 0
    try:
        original_text = baseline_path.read_text(encoding="utf-8")
        raw = json.loads(original_text)
    except (OSError, json.JSONDecodeError):
        return 0
    if not isinstance(raw, dict) or not raw:
        return 0
    changes = sum(
        max(len(vs), 1) if isinstance(vs, list) else 1
        for vs in raw.values()
    )
    rendered = "{}\n"
    if rendered != original_text:
        baseline_path.write_text(rendered, encoding="utf-8")
    return changes


def _tighten_hub_coupling_baseline(
    baseline_path: Path,
    pkgs: dict[str, str],
    deps_map: dict[str, set[str]],
) -> int:
    """Strictly lower or remove entries in ``hub_coupling_baseline.json``."""
    if not baseline_path.is_file():
        return 0
    try:
        original_text = baseline_path.read_text(encoding="utf-8")
        raw = json.loads(original_text)
        if not isinstance(raw, dict):
            return 0
    except (OSError, json.JSONDecodeError):
        return 0

    fan_in, fan_out = _compute_coupling(pkgs, deps_map)
    changes = 0
    new_in: dict[str, int] = {}
    for rel, limit in sorted((raw.get("fan_in") or {}).items()):
        if rel not in pkgs:
            changes += 1
            continue
        obs = len(fan_in[rel])
        lim = int(limit)
        if obs < lim:
            new_in[rel] = obs
            changes += 1
        else:
            new_in[rel] = lim

    new_out: dict[str, int] = {}
    for rel, limit in sorted((raw.get("fan_out") or {}).items()):
        if rel not in pkgs:
            changes += 1
            continue
        obs = len(fan_out[rel])
        lim = int(limit)
        if rel.startswith("crates/feature-") and obs <= FEATURE_LEAF_MAX_FAN_OUT:
            changes += 1
            continue
        if obs < lim:
            new_out[rel] = obs
            changes += 1
        else:
            new_out[rel] = lim

    if changes > 0:
        rendered = json.dumps(
            {"fan_in": new_in, "fan_out": new_out}, indent=2, sort_keys=True
        ) + "\n"
        if rendered != original_text:
            baseline_path.write_text(rendered, encoding="utf-8")
    return changes


def tighten_baselines(root: Path) -> dict[str, int]:
    """Tighten all architecture ratchet baselines strictly downward (never raise or add)."""
    problems: list[str] = []
    pkgs, deps_map, _manifests, root_toml = _load_active_crates(root, problems)
    if problems:
        return {}
    excluded = {
        Path(p).as_posix().rstrip("/")
        for p in root_toml.get("workspace", {}).get("exclude", [])
    }
    results: dict[str, int] = {}
    int_ratchets = (
        (LINT_SUPPRESSIONS_BASELINE_REL, _collect_lint_suppressions(root, excluded)),
        (LARGE_FN_BASELINE_REL, _collect_large_fns(root, excluded)),
        (SILENT_DISCARD_BASELINE_REL, _collect_silent_discards(root, excluded)),
        (CRATE_LOC_BASELINE_REL, _collect_crate_loc(root, excluded)),
        (SERVICES_API_BASELINE_REL, _collect_services_api(root)),
        (HUB_API_BASELINE_REL, _collect_hub_api(root)),
        (INTEGRATION_TESTS_BASELINE_REL, _collect_integration_test_binaries(root, excluded)),
        (UI_SPAWN_BASELINE_REL, _collect_ui_spawns(root)),
    )
    for rel, observed in int_ratchets:
        changed = _tighten_int_baseline(root / rel, observed)
        if changed > 0:
            results[rel] = changed
    coupling_changed = _tighten_hub_coupling_baseline(
        root / HUB_COUPLING_BASELINE_REL, pkgs, deps_map
    )
    if coupling_changed > 0:
        results[HUB_COUPLING_BASELINE_REL] = coupling_changed
    store_changed = _tighten_feature_store_baseline(
        root / FEATURE_STORE_DEPS_BASELINE_REL,
        pkgs,
        _collect_feature_store_deps(pkgs, deps_map),
    )
    if store_changed > 0:
        results[FEATURE_STORE_DEPS_BASELINE_REL] = store_changed
    return results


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
        help=(
            "Tighten all check_architecture.py ratchet baselines downward "
            "(never raises limits, never adds new keys, and does not touch large_rs_baseline.json)."
        ),
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()
    if args.update_baselines:
        tightened = tighten_baselines(root)
        if tightened:
            summary = ", ".join(f"{rel} ({n})" for rel, n in sorted(tightened.items()))
            print(f"Tightened baselines: {summary}")
        else:
            print("Baselines already tight; no changes written.")
    notices: list[str] = []
    problems = check_repo(root, notices=notices)
    is_gha = bool(os.environ.get("GITHUB_ACTIONS"))
    notice_prefix = "::notice::" if is_gha else "notice: "
    prefix = "::error::" if is_gha else "error: "
    for note in notices:
        print(f"{notice_prefix}{note}")
    for problem in problems:
        print(f"{prefix}{problem}")
    if not problems:
        print(
            f"OK: architecture DAG, Hub coupling/API budgets, Linux invariants, view IO, render hot-path, UI spawn, integration-test binary, workspace-dep, lint suppression, feature-store, large-fn, silent-discard ratchets, mimalloc ABI, and i18n keys verified in {root}"
        )
        return 0
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
