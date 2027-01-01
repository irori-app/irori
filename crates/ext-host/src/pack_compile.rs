//! Isolated offline `pack.compile` evaluator inside `irori-ext-host`.
//!
//! Creates an ephemeral QuickJS runtime with zero `host.*` APIs, zero network,
//! zero filesystem, zero env access, 32 MiB heap cap, 512 KiB stack cap, and
//! a strict 500 ms deadline enforced via atomic interrupt handler.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use rquickjs::{AsyncContext, AsyncRuntime, Ctx};
use serde_json::Value;

use crate::manifest::DEFAULT_MEMORY_LIMIT_BYTES;
use crate::sandbox::DEFAULT_STACK_LIMIT_BYTES;

/// Hard maximum execution deadline for `pack.compile` (500 ms).
pub const MAX_COMPILE_TIMEOUT_MS: u64 = 500;
/// Hard maximum module count accepted by `pack.compile`.
pub const MAX_COMPILE_MODULES: usize = 64;
/// Hard maximum total source bytes across all modules (1 MiB).
pub const MAX_COMPILE_TOTAL_BYTES: usize = 1024 * 1024;
/// Hard maximum output JSON bytes emitted by `pack.compile` (2 MiB).
pub const MAX_COMPILE_OUTPUT_BYTES: usize = 2 * 1024 * 1024;

/// Built-in declarative SDK helpers exposed when importing `"irori-pack"` or
/// `"./irori-pack.d.ts"`.
const BUILTIN_SDK_JS: &str = r#"
function definePack(spec) {
  return spec;
}
function scene(opts) {
  const composition = { version: 2, root: opts && opts.root ? opts.root : { id: "root", kind: "column" } };
  if (opts && opts.state) composition.state = opts.state;
  if (opts && opts.drawer) composition.drawer = opts.drawer;
  return { composition };
}
function stack(opts) {
  return Object.assign({ id: (opts && opts.id) || "stack", kind: "stack" }, opts || {});
}
function zStack(opts) {
  const layers = Array.isArray(opts && opts.layers) ? opts.layers : [];
  const node = { id: (opts && opts.id) || "stage", kind: "stack", layers };
  const composition = { version: 2, root: node };
  if (opts && opts.state) composition.state = opts.state;
  if (opts && opts.drawer) composition.drawer = opts.drawer;
  return { composition };
}
function hudOverlay(opts) {
  return Object.assign({ id: (opts && opts.id) || "hud", kind: "column" }, opts || {});
}
function row(opts) {
  return Object.assign({ id: (opts && opts.id) || "row", kind: "row" }, opts || {});
}
function column(opts) {
  return Object.assign({ id: (opts && opts.id) || "col", kind: "column" }, opts || {});
}
function grid(opts) {
  return Object.assign({ id: (opts && opts.id) || "grid", kind: "grid" }, opts || {});
}
function drawer(opts) {
  const out = { id: (opts && opts.id) || "all-games-drawer", kind: (opts && opts.kind) || "virtual_grid" };
  if (opts && opts.trigger_label_key !== undefined) out.trigger_label_key = opts.trigger_label_key;
  return out;
}
function virtualOrbit(opts) {
  const out = Object.assign({ id: (opts && opts.id) || "orbit", kind: "virtual_orbit" }, opts || {});
  if (typeof out.follow_selection === "boolean") {
    out.orbit = Object.assign({ follow_selection: out.follow_selection }, out.orbit || {});
    delete out.follow_selection;
  }
  return out;
}
function virtualRail(opts) {
  return Object.assign({ id: (opts && opts.id) || "rail", kind: "virtual_rail" }, opts || {});
}
function virtualGrid(opts) {
  return Object.assign({ id: (opts && opts.id) || "grid", kind: "virtual_grid" }, opts || {});
}
function virtualList(opts) {
  return Object.assign({ id: (opts && opts.id) || "list", kind: "virtual_list" }, opts || {});
}
function extensionSlot(opts) {
  const id = (opts && opts.id) || "ext-slot";
  const spec = {
    provider: (opts && opts.provider) || "",
    slot: (opts && opts.slot) || "",
  };
  if (opts && opts.fallback_text !== undefined) spec.fallback_text = opts.fallback_text;
  const out = { id, kind: "extension_slot", extension_slot: spec };
  if (opts && opts.anchor !== undefined) out.anchor = opts.anchor;
  if (opts && opts.inset !== undefined) out.inset = opts.inset;
  if (opts && opts.z_index !== undefined) out.z_index = opts.z_index;
  if (opts && opts.width_rem !== undefined) out.width_rem = opts.width_rem;
  if (opts && opts.height_rem !== undefined) out.height_rem = opts.height_rem;
  if (opts && opts.when !== undefined) out.when = opts.when;
  if (opts && opts.variants !== undefined) out.variants = opts.variants;
  if (opts && opts.focus_neighbors !== undefined) out.focus_neighbors = opts.focus_neighbors;
  return out;
}
function artwork(opts) {
  return Object.assign({ id: (opts && opts.id) || "artwork", kind: "artwork" }, opts || {});
}
function logo(opts) {
  return Object.assign({ id: (opts && opts.id) || "logo", kind: "logo" }, opts || {});
}
function title(opts) {
  return Object.assign({ id: (opts && opts.id) || "title", kind: "title" }, opts || {});
}
function metadata(opts) {
  return Object.assign({ id: (opts && opts.id) || "metadata", kind: "metadata" }, opts || {});
}
function actions(opts) {
  return Object.assign({ id: (opts && opts.id) || "actions", kind: "actions" }, opts || {});
}
function progress(opts) {
  return Object.assign({ id: (opts && opts.id) || "progress", kind: "progress" }, opts || {});
}
function button(opts) {
  return Object.assign({ id: (opts && opts.id) || "button", kind: "button" }, opts || {});
}
function spacer(opts) {
  return Object.assign({ id: (opts && opts.id) || "spacer", kind: "spacer" }, opts || {});
}
function clock(opts) {
  return Object.assign({ id: (opts && opts.id) || "clock", kind: "clock" }, opts || {});
}
function searchTrigger(opts) {
  return Object.assign({ id: (opts && opts.id) || "search-trigger", kind: "search_trigger" }, opts || {});
}
function allGamesTrigger(opts) {
  return Object.assign({ id: (opts && opts.id) || "all-games-trigger", kind: "all_games_trigger" }, opts || {});
}
function boolState(initial) {
  return { type: "bool", default: Boolean(initial) };
}
function enumState(initial, variants) {
  return { type: "enum", default: String(initial), variants: Array.isArray(variants) ? variants : [] };
}
function setState(key, value) {
  return { action: "set_state", key: String(key), value };
}
function toggleState(key) {
  return { action: "toggle_state", key: String(key) };
}
function toggleAllGames() {
  return { action: "toggle_all_games" };
}
function openSearch() {
  return { action: "open_search" };
}
function openAppearance() {
  return { action: "open_appearance" };
}
function fr(value) {
  return { unit: "fr", value };
}
function rem(value) {
  return { unit: "rem", value };
}
function pct(value) {
  return { unit: "percent", value };
}
function autoTrack() {
  return { unit: "auto" };
}
function minmax(min_rem, max_fr) {
  return { unit: "min_max", min_rem, max_fr };
}
function variant(rule) {
  return rule;
}
const __sdk = {
  definePack, scene, stack, zStack, hudOverlay, row, column, grid, drawer,
  virtualOrbit, virtualRail, virtualGrid, virtualList, extensionSlot,
  artwork, logo, title, metadata, actions, progress, button, spacer, clock,
  searchTrigger, allGamesTrigger,
  boolState, enumState, setState, toggleState, toggleAllGames, openSearch, openAppearance,
  fr, rem, pct, autoTrack, minmax, variant,
};
Object.assign(exports, __sdk);
exports.default = __sdk;
"#;

/// Compile a stripped JS module map in an isolated ephemeral QuickJS runtime
/// and return its default export as canonical JSON.
pub async fn compile_pack_modules(
    entry: &str,
    modules: &BTreeMap<String, String>,
    timeout_ms: Option<u64>,
) -> Result<Value> {
    ensure!(
        !modules.is_empty() && modules.len() <= MAX_COMPILE_MODULES,
        "pack.compile expects 1..={MAX_COMPILE_MODULES} modules"
    );
    ensure!(
        modules.contains_key(entry),
        "pack.compile entry module `{entry}` not found in payload"
    );
    let total_bytes: usize = modules.values().map(String::len).sum();
    ensure!(
        total_bytes <= MAX_COMPILE_TOTAL_BYTES,
        "pack.compile modules ({total_bytes} bytes) exceed {MAX_COMPILE_TOTAL_BYTES} byte limit"
    );

    let budget_ms = timeout_ms
        .unwrap_or(MAX_COMPILE_TIMEOUT_MS)
        .clamp(1, MAX_COMPILE_TIMEOUT_MS);
    let deadline_at = Instant::now() + Duration::from_millis(budget_ms);
    let interrupt_flag = Arc::new(AtomicBool::new(false));
    let interrupt_for_handler = interrupt_flag.clone();

    let runtime = AsyncRuntime::new().context("creating ephemeral QuickJS runtime")?;
    runtime.set_memory_limit(DEFAULT_MEMORY_LIMIT_BYTES).await;
    runtime.set_max_stack_size(DEFAULT_STACK_LIMIT_BYTES).await;
    runtime
        .set_interrupt_handler(Some(Box::new(move || {
            interrupt_for_handler.load(Ordering::Acquire) || Instant::now() >= deadline_at
        })))
        .await;

    let context = AsyncContext::full(&runtime)
        .await
        .context("creating ephemeral QuickJS context")?;

    let script = build_bundle_script(entry, modules)?;
    let flag_for_timeout = interrupt_flag.clone();
    let eval_fut = context.with(move |ctx: Ctx<'_>| -> Result<String> {
        let json_str: String = ctx
            .eval(script.as_bytes())
            .map_err(|err| format_js_error(&ctx, err))?;
        Ok(json_str)
    });

    let raw_json = match tokio::time::timeout(Duration::from_millis(budget_ms + 50), eval_fut).await
    {
        Ok(res) => res?,
        Err(_) => {
            flag_for_timeout.store(true, Ordering::Release);
            bail!("pack.compile exceeded {budget_ms} ms execution deadline");
        }
    };

    ensure!(
        raw_json.len() <= MAX_COMPILE_OUTPUT_BYTES,
        "pack.compile output ({} bytes) exceeds {MAX_COMPILE_OUTPUT_BYTES} byte limit",
        raw_json.len()
    );
    let value: Value = serde_json::from_str(&raw_json)
        .context("pack.compile default export must serialize to valid JSON")?;
    ensure!(
        value.is_object(),
        "pack.compile default export must be a manifest JSON object"
    );
    Ok(value)
}

fn format_js_error(ctx: &Ctx<'_>, err: rquickjs::Error) -> anyhow::Error {
    if matches!(err, rquickjs::Error::Exception) {
        let caught = ctx.catch();
        if let Some(exc) = caught.as_exception() {
            let msg = exc.message().unwrap_or_default();
            let stack = exc.stack().unwrap_or_default();
            if stack.is_empty() {
                return anyhow!("pack.compile JS exception: {msg}");
            }
            return anyhow!("pack.compile JS exception: {msg}\n{stack}");
        }
        return anyhow!("pack.compile JS exception: {caught:?}");
    }
    anyhow!("pack.compile QuickJS error: {err}")
}

fn build_bundle_script(entry: &str, modules: &BTreeMap<String, String>) -> Result<String> {
    let mut out = String::new();
    out.push_str("(function(){\n'use strict';\n");
    // Ensure deterministic pure compilation: forbid any accidental host globals.
    out.push_str("const __modules = Object.create(null);\n");
    out.push_str("const __cache = Object.create(null);\n");
    out.push_str("function __norm(base, spec) {\n");
    out.push_str("  if (spec === 'irori-pack' || spec === './irori-pack' || spec === './irori-pack.d.ts' || spec === './irori-pack.ts' || spec === './irori-pack.js' || spec.endsWith('/irori-pack') || spec.endsWith('/irori-pack.d.ts')) return '__builtin__:irori-pack';\n");
    out.push_str("  if (!spec.startsWith('./') && !spec.startsWith('../')) throw new Error('Disallowed import: ' + spec);\n");
    out.push_str("  const parts = base.split('/').slice(0, -1).concat(spec.split('/'));\n");
    out.push_str("  const stack = [];\n");
    out.push_str("  for (const p of parts) {\n");
    out.push_str("    if (!p || p === '.') continue;\n");
    out.push_str("    if (p === '..') { if (stack.length === 0) throw new Error('Import escapes project: ' + spec); stack.pop(); }\n");
    out.push_str("    else stack.push(p);\n");
    out.push_str("  }\n");
    out.push_str("  return './' + stack.join('/');\n");
    out.push_str("}\n");
    out.push_str("function __require(base, spec) {\n");
    out.push_str("  const key = __norm(base, spec);\n");
    out.push_str(
        "  if (Object.prototype.hasOwnProperty.call(__cache, key)) return __cache[key];\n",
    );
    out.push_str("  const factory = __modules[key];\n");
    out.push_str("  if (!factory) throw new Error('Module not found: ' + key);\n");
    out.push_str("  const exports = {};\n");
    out.push_str("  __cache[key] = exports;\n");
    out.push_str("  factory((s) => __require(key, s), exports);\n");
    out.push_str("  return exports;\n");
    out.push_str("}\n");

    out.push_str("__modules['__builtin__:irori-pack'] = function(require, exports) {\n");
    out.push_str(BUILTIN_SDK_JS);
    out.push_str("\n};\n");

    for (key, source) in modules {
        let transformed = rewrite_esm_to_cjs(source);
        let key_json = serde_json::to_string(key)?;
        out.push_str(&format!(
            "__modules[{key_json}] = function(require, exports) {{\n{transformed}\n}};\n"
        ));
    }

    let entry_json = serde_json::to_string(entry)?;
    out.push_str(&format!(
        "const __entry = __require('./', {entry_json});\n\
         const __val = __entry && Object.prototype.hasOwnProperty.call(__entry, 'default') ? __entry.default : __entry;\n\
         if (!__val || typeof __val !== 'object') throw new Error('pack entry must export default manifest object');\n\
         return JSON.stringify(__val);\n\
         }})();\n"
    ));
    Ok(out)
}

/// Rewrite simple ES module `import` and `export` declarations into CommonJS
/// `require(...)` / `exports.*` statements so QuickJS executes them without
/// needing a native filesystem loader.
fn rewrite_esm_to_cjs(source: &str) -> String {
    let mut out = String::with_capacity(source.len() + 64);
    let mut exported = Vec::new();
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0usize;
    while let Some(&line) = lines.get(i) {
        let trimmed = line.trim();
        if trimmed.starts_with("import ") {
            let mut joined = trimmed.to_string();
            let mut consumed = 1usize;
            while !joined.contains(" from ") && i + consumed < lines.len() {
                if let Some(&next) = lines.get(i + consumed) {
                    joined.push(' ');
                    joined.push_str(next.trim());
                }
                consumed += 1;
            }
            if let Some(rest) = joined.strip_prefix("import ")
                && let Some(rewritten) = rewrite_import_line(rest)
            {
                out.push_str(&rewritten);
                out.push('\n');
                i += consumed;
                continue;
            }
        }
        if let Some(rest) = trimmed.strip_prefix("export default ") {
            out.push_str("exports.default = ");
            out.push_str(rest);
            out.push('\n');
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("export const ")
            && let Some(name) = leading_ident(rest)
        {
            out.push_str("const ");
            out.push_str(rest);
            out.push('\n');
            exported.push(name.to_string());
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("export let ")
            && let Some(name) = leading_ident(rest)
        {
            out.push_str("let ");
            out.push_str(rest);
            out.push('\n');
            exported.push(name.to_string());
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("export function ")
            && let Some(name) = leading_ident(rest)
        {
            out.push_str("function ");
            out.push_str(rest);
            out.push('\n');
            exported.push(name.to_string());
            i += 1;
            continue;
        }
        out.push_str(line);
        out.push('\n');
        i += 1;
    }
    for name in exported {
        out.push_str(&format!("exports.{name} = {name};\n"));
    }
    out
}

fn rewrite_import_line(rest: &str) -> Option<String> {
    let (clause, from_part) = rest.split_once(" from ")?;
    let spec = from_part.trim().trim_end_matches(';').trim();
    let clause = clause.trim();
    if let Some(inner) = clause.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        // Convert `a as b` to `a: b` for JS destructuring.
        let bindings = inner
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|item| {
                if let Some((orig, alias)) = item.split_once(" as ") {
                    format!("{}: {}", orig.trim(), alias.trim())
                } else {
                    item.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        return Some(format!("const {{ {bindings} }} = require({spec});"));
    }
    if let Some(ns) = clause.strip_prefix("* as ") {
        return Some(format!("const {} = require({spec});", ns.trim()));
    }
    Some(format!(
        "const __imp_{clause} = require({spec}); const {clause} = (__imp_{clause} && 'default' in __imp_{clause}) ? __imp_{clause}.default : __imp_{clause};"
    ))
}

fn leading_ident(s: &str) -> Option<&str> {
    let trimmed = s.trim_start();
    let end = trimmed
        .char_indices()
        .find(|(_, c)| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '$')))
        .map_or(trimmed.len(), |(idx, _)| idx);
    let ident = trimmed.get(..end)?;
    (!ident.is_empty()).then_some(ident)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn compiles_pack_modules_deterministically_and_blocks_infinite_loops() {
        let mut mods = BTreeMap::new();
        mods.insert(
            "./tokens.ts".into(),
            "export const ACCENT = '#4FD1C5';".into(),
        );
        mods.insert(
            "./pack.ts".into(),
            r##"
import { definePack, zStack, virtualOrbit, extensionSlot } from "./irori-pack.d.ts";
import { ACCENT } from "./tokens.ts";

export default definePack({
  manifest_version: 2,
  id: "studio.console-deck",
  version: "1.0.0",
  name: "Console Deck",
  targets: ["desktop", "bigpicture"],
  seed: { background: "#0B0E14", surface: "#151B26", foreground: "#F2F6FC", accent: ACCENT },
  scenes: {
    "desktop.library": zStack({
      layers: [
        virtualOrbit({ id: "main-wheel", follow_selection: true }),
        extensionSlot({ id: "hltb", provider: "community.hltb", slot: "summary_pills" }),
      ],
    }),
  },
});
"##
            .into(),
        );

        let a = compile_pack_modules("./pack.ts", &mods, Some(500))
            .await
            .unwrap();
        let b = compile_pack_modules("./pack.ts", &mods, Some(500))
            .await
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(a["id"], "studio.console-deck");
        assert_eq!(a["seed"]["accent"], "#4FD1C5");
        assert_eq!(a["scenes"]["desktop.library"]["composition"]["version"], 2);

        // Infinite loop must be interrupted cleanly within deadline.
        let mut bad = BTreeMap::new();
        bad.insert(
            "./pack.ts".into(),
            "while (true) {} export default { id: 'never' };".into(),
        );
        assert!(
            compile_pack_modules("./pack.ts", &bad, Some(50))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn compiles_full_sdk_helpers_and_multiline_imports() {
        let mut mods = BTreeMap::new();
        mods.insert(
            "./pack.mjs".into(),
            r##"
import {
  definePack,
  scene,
  stack,
  hudOverlay,
  grid,
  row,
  column,
  drawer,
  virtualOrbit,
  virtualRail,
  artwork,
  logo,
  title,
  metadata,
  actions,
  progress,
  button,
  spacer,
  clock,
  searchTrigger,
  allGamesTrigger,
  boolState,
  enumState,
  toggleState,
  setState,
  toggleAllGames,
  openSearch,
  openAppearance,
  fr,
  rem,
  pct,
  autoTrack,
  minmax,
  variant,
} from "./irori-pack.d.ts";

export default definePack({
  manifest_version: 2,
  id: "studio.full-sdk",
  version: "1.0.0",
  name: "Full SDK",
  scenes: {
    "desktop.library": scene({
      state: {
        show_info: boolState(true),
        view_mode: enumState("orbit", ["orbit", "rail"]),
      },
      drawer: drawer({ id: "all-drawer", kind: "virtual_grid" }),
      root: stack({
        id: "stage",
        layers: [
          artwork({ id: "bg", source: "game.hero" }),
          hudOverlay({
            id: "hud",
            children: [
              row({
                id: "top",
                children: [
                  clock({ id: "clk" }),
                  spacer({ id: "sp" }),
                  searchTrigger({ id: "srch", on_press: openSearch() }),
                  allGamesTrigger({ id: "all", on_press: toggleAllGames() }),
                  button({ id: "info-btn", label: "Info", on_press: toggleState("show_info") }),
                  button({ id: "mode-btn", label: "Rail", on_press: setState("view_mode", "rail") }),
                  button({ id: "look-btn", label: "Look", on_press: openAppearance() }),
                ],
              }),
              grid({
                id: "details",
                columns: [fr(2), rem(18), pct(25), autoTrack(), minmax(12, 1)],
                when: "state.show_info",
                variants: [variant({ input_mode: "gamepad", opacity: 0.95 })],
                children: [
                  column({
                    id: "meta-col",
                    children: [logo({ id: "lg" }), title({ id: "tt" }), metadata({ id: "md" }), progress({ id: "pr" }), actions({ id: "ac" })],
                  }),
                ],
              }),
              virtualOrbit({ id: "orb", when: "state.view_mode == 'orbit'" }),
              virtualRail({ id: "rl", when: "state.view_mode == 'rail'" }),
            ],
          }),
        ],
      }),
    }),
  },
});
"##
            .into(),
        );

        let val = compile_pack_modules("./pack.mjs", &mods, Some(500))
            .await
            .unwrap();
        let comp = &val["scenes"]["desktop.library"]["composition"];
        assert_eq!(comp["version"], 2);
        assert_eq!(comp["state"]["show_info"]["type"], "bool");
        assert_eq!(comp["state"]["view_mode"]["type"], "enum");
        assert_eq!(comp["drawer"]["id"], "all-drawer");
        assert_eq!(comp["root"]["kind"], "stack");
    }
}
