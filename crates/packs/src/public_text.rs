//! Check obvious disclosures at public package and submission boundaries.
//! Re-exports the pure scene/field checker from `irori-pack-scenes` and adds
//! manifest-level checks.

pub use irori_pack_scenes::public_text::{
    Finding, check_composition, check_values, field, safe_id, sensitive,
};

use crate::PackManifest;
use anyhow::Result;
use serde_json::Value;

pub(crate) fn manifest(m: &PackManifest) -> Result<()> {
    for (key, value) in [
        ("name", &m.name),
        ("description", &m.description),
        ("author", &m.author),
        ("license", &m.license),
    ] {
        field(key, value)?;
    }
    if let Some(scenes) = m.extra.get("scenes").and_then(Value::as_object) {
        for (screen, scene) in scenes {
            if let Some(w) = scene.get("widgets") {
                check_values("widgets", w)?;
            }
            if let Some(doc) = scene.get("composition") {
                check_composition(doc).map_err(|mut issue| {
                    issue.screen = safe_id(screen);
                    issue
                })?;
            }
        }
    }
    if let Some(v) = m.extra.get("asset_credits") {
        check_values("asset_credits", v)?;
    }
    if let Some(options) = &m.options {
        check_values("options", &serde_json::to_value(options)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
