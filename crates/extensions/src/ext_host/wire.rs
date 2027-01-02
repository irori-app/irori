//! Worker protocol. Old helpers ignore the optional report flag and return
//! plain hook results. Only request an envelope after negotiation on load.
use super::ExtensionManifest;
use serde_json::{Value, json};

pub(crate) fn build_load_params(manifest: &ExtensionManifest, bundle: &str) -> Value {
    json!({ "manifest": manifest, "bundle": bundle, "report_events": manifest.events.is_legacy() })
}

pub(super) fn build_invoke_params(
    id: &str,
    hook: &str,
    payload: Value,
    slot: Option<&str>,
    timeout_ms: Option<u64>,
    invocation_id: &str,
) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("id".into(), Value::from(id));
    map.insert("hook".into(), Value::from(hook));
    map.insert("payload".into(), payload);
    map.insert("invocation_id".into(), Value::from(invocation_id));
    if let Some(slot) = slot {
        map.insert("slot".into(), Value::from(slot));
    }
    if let Some(timeout_ms) = timeout_ms {
        map.insert("timeout_ms".into(), Value::from(timeout_ms));
    }
    Value::Object(map)
}
