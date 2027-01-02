//! Isolated offline `pack.compile` evaluator inside `irori-ext-host`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use rquickjs::{AsyncContext, AsyncRuntime, Ctx};
use serde_json::Value;

use crate::manifest::DEFAULT_MEMORY_LIMIT_BYTES;
use crate::sandbox::DEFAULT_STACK_LIMIT_BYTES;

pub const MAX_COMPILE_TIMEOUT_MS: u64 = 500;
pub const MAX_COMPILE_MODULES: usize = 64;
pub const MAX_COMPILE_TOTAL_BYTES: usize = 1024 * 1024;
pub const MAX_COMPILE_OUTPUT_BYTES: usize = 2 * 1024 * 1024;

const BUILTIN_SDK_JS: &str = r#"
const nf = (name, id, kind) => ({ [name]: function(o) { return Object.assign({ id: (o && o.id) || id, kind }, o || {}); } })[name];
const scene = (o) => { const c = { version: 2, root: (o && o.root) || { id: "root", kind: "column" } }; if (o && o.state) c.state = o.state; if (o && o.drawer) c.drawer = o.drawer; return { composition: c }; };
const zStack = (o) => { const c = { version: 2, root: { id: (o && o.id) || "stage", kind: "stack", layers: Array.isArray(o && o.layers) ? o.layers : [] } }; if (o && o.state) c.state = o.state; if (o && o.drawer) c.drawer = o.drawer; return { composition: c }; };
const drawer = (o) => { const out = { id: (o && o.id) || "all-games-drawer", kind: (o && o.kind) || "virtual_grid" }; if (o && o.trigger_label_key !== undefined) out.trigger_label_key = o.trigger_label_key; return out; };
const virtualOrbit = (o) => { const out = Object.assign({ id: (o && o.id) || "orbit", kind: "virtual_orbit" }, o || {}); if (typeof out.follow_selection === "boolean") { out.orbit = Object.assign({ follow_selection: out.follow_selection }, out.orbit || {}); delete out.follow_selection; } return out; };
const extensionSlot = (o) => { const spec = { provider: (o && o.provider) || "", slot: (o && o.slot) || "" }; if (o && o.fallback_text !== undefined) spec.fallback_text = o.fallback_text; const out = { id: (o && o.id) || "ext-slot", kind: "extension_slot", extension_slot: spec }; for (const k of ["anchor","inset","z_index","width_rem","height_rem","when","variants","focus_neighbors"]) if (o && o[k] !== undefined) out[k] = o[k]; return out; };
const __sdk = {
  definePack: (s) => s, scene, zStack, drawer, virtualOrbit, extensionSlot, variant: (r) => r,
  boolState: (i) => ({ type: "bool", default: Boolean(i) }),
  enumState: (i, v) => ({ type: "enum", default: String(i), variants: Array.isArray(v) ? v : [] }),
  setState: (k, v) => ({ action: "set_state", key: String(k), value: v }),
  toggleState: (k) => ({ action: "toggle_state", key: String(k) }),
  toggleAllGames: () => ({ action: "toggle_all_games" }),
  openSearch: () => ({ action: "open_search" }),
  openAppearance: () => ({ action: "open_appearance" }),
  fr: (v) => ({ unit: "fr", value: v }), rem: (v) => ({ unit: "rem", value: v }),
  pct: (v) => ({ unit: "percent", value: v }), autoTrack: () => ({ unit: "auto" }),
  minmax: (min_rem, max_fr) => ({ unit: "min_max", min_rem, max_fr }),
};
for (const [n, id, k] of [
  ["stack","stack","stack"],["hudOverlay","hud","column"],["row","row","row"],["column","col","column"],
  ["grid","grid","grid"],["virtualRail","rail","virtual_rail"],["virtualGrid","grid","virtual_grid"],
  ["virtualList","list","virtual_list"],["artwork","artwork","artwork"],["logo","logo","logo"],
  ["title","title","title"],["metadata","metadata","metadata"],["actions","actions","actions"],
  ["progress","progress","progress"],["button","button","button"],["spacer","spacer","spacer"],
  ["clock","clock","clock"],["searchTrigger","search-trigger","search_trigger"],
  ["allGamesTrigger","all-games-trigger","all_games_trigger"],
]) __sdk[n] = nf(n, id, k);
Object.assign(exports, __sdk);
exports.default = __sdk;
"#;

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
    let interrupt = Arc::new(AtomicBool::new(false));
    let flag_h = interrupt.clone();
    let runtime = AsyncRuntime::new().context("creating ephemeral QuickJS runtime")?;
    runtime.set_memory_limit(DEFAULT_MEMORY_LIMIT_BYTES).await;
    runtime.set_max_stack_size(DEFAULT_STACK_LIMIT_BYTES).await;
    runtime
        .set_interrupt_handler(Some(Box::new(move || {
            flag_h.load(Ordering::Acquire) || Instant::now() >= deadline_at
        })))
        .await;
    let context = AsyncContext::full(&runtime)
        .await
        .context("creating ephemeral QuickJS context")?;
    let script = build_bundle_script(entry, modules)?;
    let eval_fut = context.with(move |ctx: Ctx<'_>| -> Result<String> {
        ctx.eval(script.as_bytes())
            .map_err(|err| format_js_error(&ctx, err))
    });
    let raw_json = match tokio::time::timeout(Duration::from_millis(budget_ms + 50), eval_fut).await
    {
        Ok(res) => res?,
        Err(_) => {
            interrupt.store(true, Ordering::Release);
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
            let (msg, stack) = (
                exc.message().unwrap_or_default(),
                exc.stack().unwrap_or_default(),
            );
            return if stack.is_empty() {
                anyhow!("pack.compile JS exception: {msg}")
            } else {
                anyhow!("pack.compile JS exception: {msg}\n{stack}")
            };
        }
        return anyhow!("pack.compile JS exception: {caught:?}");
    }
    anyhow!("pack.compile QuickJS error: {err}")
}

const LOADER_PRELUDE: &str = r#"(function(){
'use strict';
const __modules = Object.create(null), __cache = Object.create(null);
function __norm(base, spec) {
  if (spec === 'irori-pack' || spec === './irori-pack' || spec === './irori-pack.d.ts' || spec === './irori-pack.ts' || spec === './irori-pack.js' || spec.endsWith('/irori-pack') || spec.endsWith('/irori-pack.d.ts')) return '__builtin__:irori-pack';
  if (!spec.startsWith('./') && !spec.startsWith('../')) throw new Error('Disallowed import: ' + spec);
  const stack = [];
  for (const p of base.split('/').slice(0, -1).concat(spec.split('/'))) {
    if (!p || p === '.') continue;
    if (p === '..') { if (!stack.length) throw new Error('Import escapes project: ' + spec); stack.pop(); }
    else stack.push(p);
  }
  return './' + stack.join('/');
}
function __require(base, spec) {
  const key = __norm(base, spec);
  if (Object.prototype.hasOwnProperty.call(__cache, key)) return __cache[key];
  const f = __modules[key];
  if (!f) throw new Error('Module not found: ' + key);
  const exports = (__cache[key] = {});
  f((s) => __require(key, s), exports);
  return exports;
}
__modules['__builtin__:irori-pack'] = function(require, exports) {
"#;

fn build_bundle_script(entry: &str, modules: &BTreeMap<String, String>) -> Result<String> {
    let mut out = String::from(LOADER_PRELUDE);
    out.push_str(BUILTIN_SDK_JS);
    out.push_str("\n};\n");
    for (key, source) in modules {
        let (transformed, key_json) = (rewrite_esm_to_cjs(source), serde_json::to_string(key)?);
        out.push_str(&format!(
            "__modules[{key_json}] = function(require, exports) {{\n{transformed}\n}};\n"
        ));
    }
    let entry_json = serde_json::to_string(entry)?;
    out.push_str(&format!(
        "const __e = __require('./', {entry_json});\n\
         const __v = __e && Object.prototype.hasOwnProperty.call(__e, 'default') ? __e.default : __e;\n\
         if (!__v || typeof __v !== 'object') throw new Error('pack entry must export default manifest object');\n\
         return JSON.stringify(__v);\n}})();\n"
    ));
    Ok(out)
}

fn rewrite_esm_to_cjs(source: &str) -> String {
    let (mut out, mut exported) = (String::with_capacity(source.len() + 64), Vec::new());
    let lines: Vec<&str> = source.lines().collect();
    let mut i = 0usize;
    while let Some(&line) = lines.get(i) {
        let trimmed = line.trim();
        if trimmed.starts_with("import ") {
            let (mut joined, mut consumed) = (trimmed.to_string(), 1usize);
            while !joined.contains(" from ") && i + consumed < lines.len() {
                if let Some(&next) = lines.get(i + consumed) {
                    joined.push(' ');
                    joined.push_str(next.trim());
                }
                consumed += 1;
            }
            if let Some(rewritten) = joined.strip_prefix("import ").and_then(rewrite_import_line) {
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
        let mut matched_export = false;
        for (prefix, kw) in [
            ("export const ", "const "),
            ("export let ", "let "),
            ("export function ", "function "),
        ] {
            if let Some(rest) = trimmed.strip_prefix(prefix)
                && let Some(name) = leading_ident(rest)
            {
                out.push_str(kw);
                out.push_str(rest);
                out.push('\n');
                exported.push(name.to_string());
                matched_export = true;
                break;
            }
        }
        if !matched_export {
            out.push_str(line);
            out.push('\n');
        }
        i += 1;
    }
    for name in exported {
        out.push_str(&format!("exports.{name} = {name};\n"));
    }
    out
}

fn rewrite_import_line(rest: &str) -> Option<String> {
    let (clause, from_part) = rest.split_once(" from ")?;
    let (spec, clause) = (from_part.trim().trim_end_matches(';').trim(), clause.trim());
    if let Some(inner) = clause.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        let bindings = inner
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|it| {
                it.split_once(" as ").map_or_else(
                    || it.to_string(),
                    |(o, a)| format!("{}: {}", o.trim(), a.trim()),
                )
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
