//! Automatic JSON color repair (`--fix`) applying [`DiagnosticFix::ReplaceColor`].

use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::Path;

use anyhow::{Context as _, Result};
use serde_json::Value;

use super::{DiagnosticFix, PackDiagnostic, read_pack_file};
use crate::MAX_MANIFEST_BYTES;

fn replace(path: &Path, content: &str) -> Result<()> {
    let mut copy =
        tempfile::NamedTempFile::new_in(path.parent().context("missing pack directory")?)?;
    let permissions = std::fs::symlink_metadata(path)?.permissions();
    copy.write_all(content.as_bytes())?;
    copy.as_file().set_permissions(permissions)?;
    copy.as_file().sync_all()?;
    copy.persist(path)?;
    Ok(())
}

/// Apply all [`DiagnosticFix::ReplaceColor`] entries targeting `manifest.json`
/// fields and return `(updated_json, unique_fields_fixed)`.
pub fn apply_fixes_to_manifest_json(
    raw_json: &str,
    diagnostics: &[PackDiagnostic],
) -> Result<(String, usize)> {
    let mut root: Value =
        serde_json::from_str(raw_json).context("parse manifest.json for --fix")?;
    let mut seen_fields: HashSet<String> = HashSet::new();
    for diag in diagnostics {
        let Some(DiagnosticFix::ReplaceColor {
            field_path,
            new_value,
            ..
        }) = &diag.fix
        else {
            continue;
        };
        if field_path.contains(':') {
            // External file fix (handled by `apply_fixes_to_pack_dir`).
            continue;
        }
        if set_json_field_path(&mut root, field_path, Value::String(new_value.clone())) {
            seen_fields.insert(field_path.clone());
        }
    }
    let rendered = serde_json::to_string_pretty(&root).context("serialize fixed manifest.json")?;
    Ok((format!("{rendered}\n"), seen_fields.len()))
}

/// Apply all [`DiagnosticFix::ReplaceColor`] fixes to `manifest.json` (and any
/// referenced v1 palette JSON files) inside `pack_dir`.
pub fn apply_fixes_to_pack_dir(pack_dir: &Path, diagnostics: &[PackDiagnostic]) -> Result<usize> {
    let manifest_path = pack_dir.join("manifest.json");
    let raw = String::from_utf8(read_pack_file(
        pack_dir,
        "manifest.json",
        MAX_MANIFEST_BYTES,
    )?)?;
    let (updated, mut applied) = apply_fixes_to_manifest_json(&raw, diagnostics)?;
    if applied > 0 {
        replace(&manifest_path, &updated)?;
    }

    // Also handle fixes targeting external v1 palette files encoded as `<rel_path>:<field>`.
    let mut by_file: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for diag in diagnostics {
        if let Some(DiagnosticFix::ReplaceColor {
            field_path,
            new_value,
            ..
        }) = &diag.fix
            && let Some((rel, key)) = field_path.split_once(':')
        {
            by_file
                .entry(rel.to_string())
                .or_default()
                .push((key.to_string(), new_value.clone()));
        }
    }
    for (rel, edits) in by_file {
        let Some(clean) = irori_core_io::archive_guard::relative_entry_path(Path::new(&rel)) else {
            continue;
        };
        let path = pack_dir.join(clean);
        let text = read_pack_file(pack_dir, &rel, MAX_MANIFEST_BYTES)?;
        let mut val: Value = serde_json::from_slice(&text)
            .with_context(|| format!("parse external palette {}", path.display()))?;
        let mut seen_keys: HashSet<String> = HashSet::new();
        for (key, new_value) in edits {
            if set_json_field_path(&mut val, &key, Value::String(new_value)) {
                seen_keys.insert(key);
            }
        }
        if !seen_keys.is_empty() {
            let rendered = serde_json::to_string_pretty(&val)?;
            replace(&path, &format!("{rendered}\n"))?;
            applied += seen_keys.len();
        }
    }

    Ok(applied)
}

fn set_json_field_path(root: &mut Value, field_path: &str, new_val: Value) -> bool {
    // Handle `desktop.colors.<key-with-dots>` cleanly without splitting the color token key.
    if let Some(color_key) = field_path.strip_prefix("desktop.colors.") {
        let Some(colors_obj) = root
            .get_mut("desktop")
            .and_then(|d| d.get_mut("colors"))
            .and_then(Value::as_object_mut)
        else {
            return false;
        };
        colors_obj.insert(color_key.to_string(), new_val);
        return true;
    }

    let parts: Vec<&str> = field_path.split('.').collect();
    let mut cur = root;
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        let Some(next) = cur.get_mut(*part) else {
            return false;
        };
        cur = next;
    }
    let Some(last) = parts.last() else {
        return false;
    };
    if let Some(obj) = cur.as_object_mut() {
        obj.insert((*last).to_string(), new_val);
        true
    } else {
        false
    }
}
