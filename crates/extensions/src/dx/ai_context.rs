//! Self-contained AI authoring context generator (`irori ext ai-context`) and
//! minimal permission inference from a plain-language goal description.

use anyhow::Result;
use serde_json::{Value, json};

use super::{ExtCliOutput, ExtensionKind, flag_value, irori_d_ts};
use crate::ui_slot::surface::surface_capabilities;

const META_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ai_context_meta.json.zst"));

fn push_unique(events: &mut Vec<&'static str>, ev: &'static str) {
    if !events.contains(&ev) {
        events.push(ev);
    }
}

/// Infer minimal suggested manifest permissions and starter events from `kind`
/// and a plain-language `goal` description.
pub(crate) fn infer_minimal_manifest(kind: ExtensionKind, goal: &str) -> Value {
    let lower = goal.to_ascii_lowercase();
    let mut perms = serde_json::Map::new();
    let mut events: Vec<&'static str> = Vec::new();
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
    let has = |terms: &[&str]| terms.iter().any(|k| lower.contains(k));
    if has(&["achievement", "trophy", "conquista"]) {
        perms.insert("achievements_read".into(), json!(true));
        perms.insert("achievements_write".into(), json!(true));
        push_unique(&mut events, "game.started");
    }
    if has(&["download", "queue", "pause"]) {
        perms.insert("downloads_read".into(), json!(true));
        perms.insert("downloads_control".into(), json!(true));
    }
    if has(&["launch", "veto", "before"]) {
        perms.insert("pre_launch_hook".into(), json!(true));
        push_unique(&mut events, "launch.before");
    }
    if has(&["wizard", "dialog", "surface", "overlay"]) {
        push_unique(&mut events, "ui.surface");
    }
    if has(&["http", "api", "web"]) {
        perms
            .entry("hosts")
            .or_insert_with(|| json!(["https://example.org"]));
    }
    if has(&["save", "cache", "state"]) {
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
    let mut packet: Value = zstd::stream::decode_all(META_ZST)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({}));
    if let Some(obj) = packet.as_object_mut() {
        obj.insert("kind".into(), json!(format!("{kind:?}")));
        obj.insert("goal".into(), json!(goal));
        obj.insert(
            "suggested_manifest".into(),
            infer_minimal_manifest(kind, goal),
        );
        obj.insert("surfaces".into(), surface_capabilities());
        obj.insert("sdk_dts".into(), json!(irori_d_ts()));
    }
    packet
}

pub(super) fn run(args: &[String]) -> Result<ExtCliOutput> {
    let kind = match flag_value(args, "--kind") {
        Some(raw) => raw.parse::<ExtensionKind>()?,
        None => ExtensionKind::default(),
    };
    let goal = flag_value(args, "--goal")
        .map(String::as_str)
        .unwrap_or("Build a sandboxed Irori extension");
    let packet = build_ai_context(kind, goal);
    let stdout = if args.iter().any(|a| a == "--json") {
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
