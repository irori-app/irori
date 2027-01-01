"""Check screen ownership, modal boundaries and compatibility in every PR."""
from __future__ import annotations

import argparse
from collections import Counter
import json
from pathlib import Path
import re
import subprocess
import sys

import check_architecture as architecture

ROOT = Path(__file__).resolve().parents[2]
INDEX = "crates/pack-scenes/src/surfaces/generated.rs"
CATALOG = "crates/packs/examples/SURFACES.md"
# First-party navigation kinds. New variants are discovered from the enum.
REQUIRED = {"Route", "SettingsSection", "GameSection", "GamePanel", "AddonsTab", "Host"}
# Keep the Studio interchange format stable without advertising these as
# native destinations in the 1.7.1 desktop registry.
PORTABLE = {
    "drawer.root": "QuickAccess",
    "overlay.menu": "Menu",
    "screen.home": "Home",
    "screen.launch": "Launch",
    "screen.library": "Library",
    "window.achievement": "Achievement",
}
MODAL = "crates/ui-kit/src/native.rs"
WINDOW = "crates/ui/src/theme_registry.rs"
RAW = re.compile(
    r"\b(?:gpui_kit|gpui|WindowExt|AppContext)\s*::\s*open_(?:window|dialog|alert_dialog|sheet(?:_at)?)\b"
    r"|\.\s*open_(?:dialog|alert_dialog|sheet(?:_at)?)\s*\("
    r"|\.\s*open_window\s*\("
    r"|\buse\s+(?:gpui_kit|gpui)\s*::\s*\{[^;]*?\bopen_(?:window|dialog|alert_dialog|sheet(?:_at)?)\b"
)
DECL = re.compile(r"theme_destinations!\s*\{\s*(\w+)\s*\{(.*?)\n\s*\}\s*\}", re.S)
ENTRY = re.compile(
    r'^\s*Self::(\w+)(?:\(\.\.\)|\s*\{\s*\.\.\s*\})?\s*=>\s*'
    r'"([a-z][a-z0-9-]*(?:\.[a-z][a-z0-9-]*)*)"\s*:\s*'
    r'(Inherit|(?:Editable|Protected)\(\w+\));\s*$'
)
INSTALL = re.compile(r"theme_registry\s*::\s*register\s*::\s*<\s*(?:\w+\s*::\s*)*(\w+)\s*>\s*\(")
SCREEN_ID = re.compile(r'"[a-z][a-z0-9.-]*"')
TEST = re.compile(r"#\s*\[\s*(?:(?:gpui_kit|gpui|tokio)\s*::\s*)?test\b[^\]]*\]")


def cfg_scope(hit: re.Match[str]) -> str:
    """Only remove items impossible in a non-test build, across all platforms."""
    if not re.search(r"\btest\b", hit[1]):
        return hit[0]
    # True / False / unknown. A platform or feature is unknown. A real
    # provider behind any(windows, test) is therefore still in scope.
    predicate = re.sub(r'\s+|="[^"]*"', '', hit[1])
    predicate = re.sub(r'\btest\b', '0', predicate)

    def reduce(group):
        op, args = group.groups()
        values = args.rstrip(",").split(",") if args else []
        if op == "not":
            return {"0": "1", "1": "0"}.get(args, "?")
        decisive = "1" if op == "any" else "0"
        if decisive in values:
            return decisive
        return "?" if any(v not in ("0", "1") for v in values) else str(1 - int(decisive))

    while "(" in predicate:
        simplified = re.sub(r"\b(any|all|not)\(([^()]*)\)", reduce, predicate)
        if simplified == predicate:
            break
        predicate = simplified
    marker = "test" if predicate == "0" else "platform"
    return f"#[cfg({marker})]" + "\n" * hit[0].count("\n")


def production(src: str) -> str:
    # Retain IDs in real Rust code only. A block comment, a doc example, an
    # embedded string or a test fixture cannot install a provider.
    code = architecture._strip_comments_and_strings(src, keep_literal=SCREEN_ID)
    code = re.sub(r"#\s*\[\s*cfg\s*\(([^\]]*)\)\s*\]", cfg_scope, code)
    return architecture._strip_test_items(TEST.sub("#[cfg(test)]", code))


# Anchor at the binding call, never at the declaration, a preset or an ID in
# the test suite. A registered template still needs a native host to read it.
LOOKUP = re.compile(
    r'(?:\bscene\s*::\s*desktop|\bself(?:\s*\.\s*scenes)?\s*\.\s*scene|'
    r'\bscenes\s*\.\s*0\s*\.\s*get)\s*\(\s*"([a-z][a-z0-9.-]*)"'
)


def binding_errors(name: str, code: str, consumers: dict[str, str]) -> list[str]:
    errors = []
    for hit in LOOKUP.finditer(code):
        key = hit[1]
        # A discarded read does not connect the view. Only reject obvious
        # discards here. Runtime tests check the actual effect on layout.
        start = max(code.rfind(token, 0, hit.start()) for token in "{;}")
        lead = code[start + 1:hit.start()].strip()
        discarded = re.search(r"(?:let\s+_\s*=|\bdrop\s*\()\s*(?:\w+::)*$", lead)
        if discarded or (re.fullmatch(r"(?:\w+::)*", lead)
                         and re.match(r"[^;{}]*?\)\s*;", code[hit.end():])):
            line = code.count("\n", 0, hit.start()) + 1
            errors.append(f"{name}:{line}: {key} discards the theme. Apply its result to the native view")
        consumers.setdefault(key, name)
    return errors


def sources(root: Path) -> dict[str, str]:
    files = {}
    for path in sorted((root / "crates").glob("*/src/**/*.rs")):
        name = path.relative_to(root).as_posix()
        if architecture._is_test_path(name):
            continue
        owner = path.relative_to(root).parts[1]
        # The standalone Big Screen hosts retain their own native windows.
        if owner in {"ui-bigpicture", "feature-bigpicture"} or owner.startswith("feature-bp-"):
            continue
        if owner not in {"ui", "ui-kit", "packs", "pack-scenes", "ui-widgets", "settings-registry", "irori"} and not owner.startswith("feature-"):
            continue
        src = path.read_text()
        if any(k in src for k in ("theme_destinations!", "theme_registry", "open_", "enum ")) or LOOKUP.search(src):
            files[name] = src
    return files


def boundaries(path: str, src: str) -> list[str]:
    if not RAW.search(src):
        return []
    code = production(src)
    allowed = {
        WINDOW: ["gpui_kit::open_window"],
        MODAL: [".open_dialog(", ".open_alert_dialog(", ".open_sheet("],
    }.get(path, [])
    errors = []
    for hit in RAW.finditer(code):
        if hit[0] in allowed:
            allowed.remove(hit[0])
        else:
            line = code.count("\n", 0, hit.start()) + 1
            errors.append(f"{path}:{line}: unregistered entry {hit[0]}. Use theme_registry::open or native::dialog/alert/sheet")
    return errors


def variants(code: str, kind: str) -> set[str]:
    """Read the outer cases only, including compact and attributed enums."""
    match = re.search(r"\benum\s+" + re.escape(kind) + r"\s*\{", code)
    if not match:
        return set()
    cases = set()
    depth, start = 0, True
    for token in re.finditer(r"\w+|[][{},()]", code[match.end():]):
        word = token[0]
        if word in "[{(":
            depth += 1
        elif word in "]})":
            if not depth:
                break
            depth -= 1
        elif not depth and word == ",":
            start = True
        elif not depth and start:
            cases.add(word)
            start = False
    return cases


def inspect(files: dict[str, str], required=REQUIRED) -> tuple[dict, list[str]]:
    rows = {}
    groups = {}
    installed = Counter()
    consumers = {}
    errors = []
    owners = {}
    declarations = {}
    for name, src in files.items():
        if architecture._is_test_path(name):
            continue
        errors.extend(boundaries(name, src))
        if not ("theme_destinations!" in src or "theme_registry" in src
                or LOOKUP.search(src) or "enum " in src):
            continue
        code = production(src)
        if "/appearance/studio/" not in name:
            errors.extend(binding_errors(name, code, consumers))
        installed.update(INSTALL.findall(code))
        for kind in re.findall(r"\benum\s+(\w+)\s*\{", code):
            owners.setdefault(kind, {})[name] = code
        for kind, body in DECL.findall(code):
            declarations[kind] = name
            if kind in groups:
                errors.append(f"{name}: duplicate declaration for {kind}")
            cases = groups[kind] = set()
            for line in body.splitlines():
                line = line.partition("//")[0].strip()
                if not line:
                    continue
                match = ENTRY.fullmatch(line)
                if not match:
                    errors.append(f"{name}: {kind} requires a named variant, stable ID and explicit policy: {line}")
                    continue
                case, key, policy = match.groups()
                if key in rows or len(key) > 80:
                    errors.append(f"{name}: duplicate or invalid screen ID {key}")
                if case in cases:
                    errors.append(f"{name}: duplicate policy for {kind}::{case}")
                cases.add(case)
                rows[key] = (f"{kind}::{case}", policy, name)
    for kind in sorted(required | groups.keys()):
        if kind not in groups:
            errors.append(f"{kind} requires theme_destinations! in its owning module")
            continue
        if installed[kind] != 1:
            errors.append(f"{kind}: expected one theme_registry::register in feature init, got {installed[kind]}")
        # Prefer the declaration's file when several features have a Tab.
        candidates = owners.get(kind, {})
        decl = declarations[kind]
        if decl not in candidates:
            decl = next(iter(candidates)) if len(candidates) == 1 else None
        if not decl:
            errors.append(f"{kind}: missing or ambiguous enum owner")
            continue
        actual = variants(candidates[decl], kind)
        for case in sorted(actual ^ groups[kind]):
            errors.append(f"{decl}: {kind}::{case} and theme_destinations! disagree")
    for key, (_, policy, path) in rows.items():
        if policy.startswith("Editable(") and key not in consumers:
            errors.append(f"{path}: {key} declares {policy} without a native theme lookup. Connect the host or use Inherit")
    for key, path in consumers.items():
        if not rows.get(key, ("", ""))[1].startswith("Editable("):
            errors.append(f"{path}: {key} has a theme lookup without editable policy")
    for key in ("native.dialog", "native.sheet", "native.alert"):
        if "Host" in required and not rows.get(key, ("", ""))[1].startswith("Protected("):
            errors.append(f"{key} must remain protected")
    return rows, errors


def compatibility(rows, previous):
    errors = []
    for key, old in re.findall(r"^\| `([^`]+)` \| [^|]*\| `([^`]+)`", previous, re.M):
        current = rows.get(key)
        if not current or (current[1] != old and old != "Inherit"):
            errors.append(f"{key}: lost {old}. Preserve the ID and its contract, or supply a tested migration")
    return errors


def reference(rows):
    lines = [
        "# Theme screen policies", "",
        "Generated by `python3 .github/scripts/check_theme_surfaces.py --write`.",
        "The installed desktop set depends on the platform and compiled features.",
        "Studio also preserves the following templates for project exchange. "
        "They do not register new Big Screen layouts in 1.7.1.",
        ", ".join(f"`{key}`" for key in sorted(PORTABLE)) + ".",
        "Child controls inherit their screen. Dialogs, alerts and sheets always use native controls.", "",
        "| Stable ID | Destination | Policy | Declaration |", "| --- | --- | --- | --- |",
    ]
    for key, (dest, policy, path) in sorted(rows.items()):
        lines.append(f"| `{key}` | `{dest}` | `{policy}` | [source](../../../{path}) |")
    return "\n".join(lines) + "\n"


def index(rows):
    # The offline CLI cannot import feature crates. Derive its allowlist from
    # the very same declarations. Only the live registry can enable rendering.
    lines = [
        "//! Generated by check_theme_surfaces.py --write. Do not edit by hand.",
        "use super::Template;", "",
        "pub const EDITABLE: &[(&str, Template)] = &[",
    ]
    policies = {key: f"Editable({kind})" for key, kind in PORTABLE.items()}
    policies.update({key: policy for key, (_, policy, _) in rows.items()})
    for key, policy in sorted(policies.items()):
        match = re.fullmatch(r"Editable\((\w+)\)", policy)
        if match:
            lines.append(f'    ("{key}", Template::{match[1]}),')
    return "\n".join(lines + [
        "];", "",
        "pub fn template(id: &str) -> Option<Template> {",
        "    EDITABLE",
        "        .iter()",
        "        .find_map(|&(key, value)| (key == id).then_some(value))",
        "}", "",
    ])


GUIDE = "crates/packs/examples/SCENES.md"


def scene_fields(schema):
    """Follow scene references once, including recursive nodes and inline objects."""
    fields = {"scenes"}
    seen = set()

    def visit(spec, owner):
        if "$ref" in spec:
            key = spec["$ref"].removeprefix("#/$defs/")
            if key not in seen:
                seen.add(key)
                # Local references may point to a reusable property of a
                # definition as well as the definition itself. Never fetch URLs.
                target = schema["$defs"]
                for token in key.split("/"):
                    part = token.replace("~1", "/").replace("~0", "~")
                    target = target[part]
                visit(target, part)
        for name, child in spec.get("properties", {}).items():
            fields.add(f"{owner}.{name}")
            visit(child, name)
        for wrapper in ("items", "additionalProperties", "then", "else"):
            if isinstance(spec.get(wrapper), dict):
                visit(spec[wrapper], owner)

    visit(schema["properties"]["scenes"], "scenes")
    return fields


def field_errors(schema, guide):
    table = guide.partition("### Field contract")[2].split("\n#", 1)[0]
    documented = Counter()
    errors = []
    for line in table.splitlines():
        if not line.startswith("| ") or line.startswith(("| Field |", "| ---")):
            continue
        cells = [part.strip() for part in line.strip("|").split("|")]
        if len(cells) != 4 or not all(cells):
            errors.append(f"{GUIDE}: supply field, range, default and usage for {cells[0]}")
        documented.update(name.strip() for name in cells[0].split(","))
    expected = scene_fields(schema)
    for name in sorted(expected | documented.keys()):
        if name not in expected:
            errors.append(f"{GUIDE}: unknown scene field {name}")
        elif documented[name] != 1:
            errors.append(f"{GUIDE}: expected one row for {name}, found {documented[name]}")
    return errors


def main():
    args = argparse.ArgumentParser()
    args.add_argument("--base", help="compare published capabilities to a PR base commit")
    args.add_argument("--write", action="store_true")
    opts = args.parse_args()
    rows, errors = inspect(sources(ROOT))
    schema = json.loads((ROOT / "crates/packs/src/pack-v2.schema.json").read_text(encoding="utf-8"))
    errors.extend(field_errors(schema, (ROOT / GUIDE).read_text(encoding="utf-8")))
    path = ROOT / CATALOG
    current = path.read_text() if path.exists() else ""
    errors.extend(compatibility(rows, current))
    if opts.base:
        if not re.fullmatch("[a-f0-9]{40}", opts.base):
            args.error("expected a full commit SHA")
        paths = subprocess.check_output(["git", "ls-tree", "--name-only", opts.base, "--", CATALOG], cwd=ROOT)
        if paths:
            previous = subprocess.check_output(["git", "show", f"{opts.base}:{CATALOG}"], cwd=ROOT, text=True)
            errors.extend(compatibility(rows, previous))
    generated = ROOT / INDEX
    if not errors and opts.write:
        generated.write_text(index(rows))
    elif not generated.exists() or generated.read_text() != index(rows):
        errors.append(f"{INDEX} is stale. Run python3 .github/scripts/check_theme_surfaces.py --write")
    if not errors and opts.write:
        path.write_text(reference(rows))
    elif current != reference(rows):
        errors.append(f"{CATALOG} is stale. Run python3 .github/scripts/check_theme_surfaces.py --write")
    if errors:
        print("\n".join(dict.fromkeys(errors)), file=sys.stderr)
        return 1
    counts = Counter(p.split("(")[0] for _, p, _ in rows.values())
    print(f"OK: {len(rows)} theme destinations {dict(counts)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
