//! Self-contained AI authoring context generator (`irori ext ai-context`) and
//! minimal permission inference from a plain-language goal description.

use anyhow::Result;
use serde_json::{Map, Value, json};

use super::{ExtCliOutput, ExtensionKind, flag_value, irori_d_ts};
use crate::ui_slot::surface::surface_capabilities;

const META_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ai_context_meta.json.zst"));

pub(crate) fn infer_minimal_manifest(kind: ExtensionKind, goal: &str) -> Value {
    let lower = goal.to_ascii_lowercase();
    let (mut perms, mut events) = (Map::new(), Vec::<&'static str>::new());
    let (k_perm, k_val, k_evs): (&str, Value, &[&str]) = match kind {
        ExtensionKind::General => ("library_read", json!(true), &["metadata.resolve"]),
        ExtensionKind::UiSlot => ("ui_slots", json!(["game_page_section"]), &["ui.slot"]),
        ExtensionKind::StoreAdapter => (
            "store_adapter",
            json!(true),
            &["store.descriptor", "store.games"],
        ),
        ExtensionKind::Collection => ("library_read", json!(true), &["collection.filter"]),
        ExtensionKind::Artwork => ("hosts", json!(["https://example.org"]), &["artwork.search"]),
    };
    perms.insert(k_perm.into(), k_val);
    events.extend_from_slice(k_evs);
    for &(terms, ps, ev) in &[
        (
            &["achievement", "trophy", "conquista"][..],
            &["achievements_read", "achievements_write"][..],
            Some("game.started"),
        ),
        (
            &["download", "queue", "pause"],
            &["downloads_read", "downloads_control"],
            None,
        ),
        (
            &["launch", "veto", "before"],
            &["pre_launch_hook"],
            Some("launch.before"),
        ),
        (
            &["wizard", "dialog", "surface", "overlay"],
            &[],
            Some("ui.surface"),
        ),
        (&["save", "cache", "state"], &["kv"], None),
    ] {
        if terms.iter().any(|t| lower.contains(t)) {
            for p in ps {
                perms.insert((*p).into(), json!(true));
            }
            if let Some(e) = ev
                && !events.contains(&e)
            {
                events.push(e);
            }
        }
    }
    if ["http", "api", "web"].iter().any(|t| lower.contains(t)) {
        perms
            .entry("hosts")
            .or_insert_with(|| json!(["https://example.org"]));
    }
    json!({
        "$schema": "./extension-v1.schema.json", "manifest_version": 1, "api_version": "1",
        "id": "community.my-extension", "name": "My Extension", "version": "0.1.0",
        "entry": "index.ts", "events": events, "permissions": Value::Object(perms)
    })
}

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
    let kind = flag_value(args, "--kind")
        .map(|r| r.parse::<ExtensionKind>())
        .transpose()?
        .unwrap_or_default();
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
