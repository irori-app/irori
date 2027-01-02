//! Self-contained AI authoring context generator (`irori ext ai-context`) and
//! minimal permission inference from a plain-language goal description.

use anyhow::Result;
use serde_json::{Value, json};

use super::{ExtCliOutput, ExtensionKind, flag_value, irori_d_ts};
use crate::ui_slot::surface::surface_capabilities;

/// Infer minimal suggested manifest permissions and starter events from `kind`
/// and a plain-language `goal` description.
pub(crate) fn infer_minimal_manifest(kind: ExtensionKind, goal: &str) -> Value {
    let lower = goal.to_ascii_lowercase();
    let mut perms = serde_json::Map::new();
    let mut events: Vec<&str> = Vec::new();

    match kind {
        ExtensionKind::General => {
            perms.insert("library_read".into(), json!(true));
            events.push("metadata.resolve");
        }
        ExtensionKind::UiSlot => {
            perms.insert("ui_slots".into(), json!(["game_page_section"]));
            events.push("ui.slot");
        }
        ExtensionKind::StoreAdapter => {
            perms.insert("store_adapter".into(), json!(true));
            events.extend(["store.descriptor", "store.games"]);
        }
        ExtensionKind::Collection => {
            perms.insert("library_read".into(), json!(true));
            events.push("collection.filter");
        }
        ExtensionKind::Artwork => {
            perms.insert("hosts".into(), json!(["https://example.org"]));
            events.push("artwork.search");
        }
    }

    if lower.contains("achievement") || lower.contains("trophy") || lower.contains("conquista") {
        perms.insert("achievements_read".into(), json!(true));
        perms.insert("achievements_write".into(), json!(true));
        if !events.contains(&"game.started") {
            events.push("game.started");
        }
    }
    if lower.contains("download") || lower.contains("queue") || lower.contains("pause") {
        perms.insert("downloads_read".into(), json!(true));
        perms.insert("downloads_control".into(), json!(true));
    }
    if lower.contains("launch") || lower.contains("veto") || lower.contains("before") {
        perms.insert("pre_launch_hook".into(), json!(true));
        if !events.contains(&"launch.before") {
            events.push("launch.before");
        }
    }
    if (lower.contains("wizard")
        || lower.contains("dialog")
        || lower.contains("surface")
        || lower.contains("overlay"))
        && !events.contains(&"ui.surface")
    {
        events.push("ui.surface");
    }
    if lower.contains("http") || lower.contains("api") || lower.contains("web") {
        perms
            .entry("hosts")
            .or_insert_with(|| json!(["https://example.org"]));
    }
    if lower.contains("save") || lower.contains("cache") || lower.contains("state") {
        perms.insert("kv".into(), json!(true));
    }

    json!({
        "$schema": "./extension-v1.schema.json",
        "manifest_version": 1,
        "api_version": "1",
        "id": "community.my-extension",
        "name": "My Extension",
        "version": "0.1.0",
        "entry": "index.ts",
        "events": events,
        "permissions": Value::Object(perms)
    })
}

/// Generate a closed-loop AI authoring context packet (`--kind`, `--goal`, `--json`).
pub(crate) fn build_ai_context(kind: ExtensionKind, goal: &str) -> Value {
    let manifest = infer_minimal_manifest(kind, goal);
    json!({
        "schema": "irori.ext.ai_context.v1",
        "api_version": "1",
        "typescript_zero_node": true,
        "kind": format!("{kind:?}"),
        "goal": goal,
        "suggested_manifest": manifest,
        "security_invariants": [
            "Default-deny permissions: declare only the minimum permissions required.",
            "Never hardcode secrets or personal paths; use host.secrets or files.pick handles.",
            "Return validated declarative UI nodes (depth <= 24, nodes <= 4000, state <= 256 KiB).",
            "Interactive operations (files.pick, launch.start, ui.open_surface, set_view) require a user gesture.",
            "Avoid control characters and invisible/bidi Unicode format characters in UI strings."
        ],
        "surfaces": surface_capabilities(),
        "verification_commands": [
            "irori ext check --hub <dir>",
            "irori ext test --matrix <dir> --json"
        ],
        "sdk_dts": irori_d_ts()
    })
}

pub(super) fn run(args: &[String]) -> Result<ExtCliOutput> {
    let json_mode = args.iter().any(|a| a == "--json");
    let kind = match flag_value(args, "--kind") {
        Some(raw) => raw.parse::<ExtensionKind>()?,
        None => ExtensionKind::default(),
    };
    let goal = flag_value(args, "--goal")
        .map(String::as_str)
        .unwrap_or("Build a sandboxed Irori extension");
    let packet = build_ai_context(kind, goal);
    let stdout = if json_mode {
        format!("{}\n", serde_json::to_string_pretty(&packet)?)
    } else {
        format!(
            "# Irori Extension AI Authoring Context\nKind: {kind:?}\nGoal: {goal}\nTypeScript: supported natively (`entry: \"index.ts\"`, zero Node.js)\n\nSuggested manifest:\n{}\n\nVerify with:\n  irori ext check --hub <dir>\n  irori ext test --matrix <dir> --json\n",
            serde_json::to_string_pretty(&packet["suggested_manifest"])?
        )
    };
    Ok(ExtCliOutput {
        exit_code: 0,
        stdout,
        stderr: String::new(),
    })
}
