//! RPCS3 native patch database (`patches/patch.yml` & `config/patch_config.yml`)
//! with non-destructive per-hash toggle writes and 1-click refresh from
//! `https://rpcs3.net/compatibility?patch&api=v1&v=1.2`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context as _, Result, bail};

use super::{
    CheatEntry, CheatListResult, GameCheatContext, PatchUpdateReport, RaCompatibility,
    atomic_write_bytes, atomic_write_text, classify_category, detect_serial, sha256_hex,
};
use crate::cheevos::{Roots, rpcs3_root};
use crate::discovery::Installation;

const RPCS3_PATCH_API_URL: &str = "https://rpcs3.net/compatibility?patch&api=v1&v=1.2";

pub(crate) fn list(
    ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
) -> Result<CheatListResult> {
    let root = rpcs3_root(install, roots);
    let serial = ctx
        .serial
        .clone()
        .or_else(|| detect_serial(ctx.rom_path.as_deref(), ctx.system.as_deref()));
    let cfg_path = root.join("config").join("patch_config.yml");
    let enabled_map = read_patch_config(&cfg_path);

    let mut entries = Vec::new();
    let Some(serial_str) = serial.clone() else {
        return Ok(CheatListResult {
            engine_id: "rpcs3".into(),
            serial: None,
            entries,
            can_update_official: true,
            can_add_custom_gecko: false,
            config_path: Some(cfg_path),
        });
    };

    let mut seen = BTreeSet::new();
    for file in [
        root.join("patches").join("patch.yml"),
        root.join("patches").join("imported_patch.yml"),
    ] {
        if let Ok(text) = std::fs::read_to_string(&file) {
            for (hash, name) in parse_rpcs3_patches(&text, &serial_str) {
                let id = format!("{hash}::{name}");
                if seen.insert(id.clone()) {
                    let enabled = enabled_map.get(&id).copied().unwrap_or(false);
                    let cat = classify_category(&name, None);
                    entries.push(CheatEntry {
                        id,
                        name,
                        group: Some(hash),
                        category: cat,
                        enabled,
                        ra_compat: RaCompatibility::Unknown,
                    });
                }
            }
        }
    }

    Ok(CheatListResult {
        engine_id: "rpcs3".into(),
        serial,
        entries,
        can_update_official: true,
        can_add_custom_gecko: false,
        config_path: Some(cfg_path),
    })
}

pub(crate) fn toggle(
    _ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
    cheat_id: &str,
    enabled: bool,
) -> Result<()> {
    let (hash, name) = cheat_id
        .split_once("::")
        .context("invalid RPCS3 patch identifier")?;
    let cfg_path = rpcs3_root(install, roots)
        .join("config")
        .join("patch_config.yml");
    let existing = std::fs::read_to_string(&cfg_path).unwrap_or_default();
    let updated = set_patch_config_entry(&existing, hash, name, enabled);
    atomic_write_text(&cfg_path, &updated)
}

pub(crate) async fn update_official_patches(
    install: &Installation,
    roots: &Roots,
    client: &reqwest::Client,
) -> Result<PatchUpdateReport> {
    let resp = client
        .get(RPCS3_PATCH_API_URL)
        .send()
        .await
        .context("downloading RPCS3 patch database")?
        .error_for_status()
        .context("RPCS3 patch database HTTP status error")?;
    let bytes = resp.bytes().await.context("reading RPCS3 patch database")?;
    if bytes.is_empty() {
        bail!("downloaded RPCS3 patch database is empty");
    }
    let text = std::str::from_utf8(&bytes).context("RPCS3 patch response is not UTF-8")?;
    let yaml_bytes = extract_rpcs3_yaml_payload(text);
    let sha256 = sha256_hex(yaml_bytes.as_bytes());
    let target = rpcs3_root(install, roots).join("patches").join("patch.yml");
    let backup = if target.is_file() {
        let prev = target.with_extension("yml.previous");
        std::fs::copy(&target, &prev)
            .with_context(|| format!("backing up {}", target.display()))?;
        Some(prev)
    } else {
        None
    };
    atomic_write_bytes(&target, yaml_bytes.as_bytes())?;
    Ok(PatchUpdateReport {
        engine_id: "rpcs3".into(),
        bytes: yaml_bytes.len() as u64,
        sha256,
        backup_path: backup,
    })
}

fn extract_rpcs3_yaml_payload(raw: &str) -> String {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw)
        && let Some(yml) = val.get("patch").and_then(|v| v.as_str())
    {
        return yml.to_owned();
    }
    raw.to_owned()
}

/// Extract `(hash, patch_name)` pairs from `patch.yml` whose `Games:` block
/// mentions `serial`.
fn parse_rpcs3_patches(text: &str, serial: &str) -> Vec<(String, String)> {
    let needle = serial.to_ascii_uppercase().replace('-', "");
    let mut out = Vec::new();
    let mut cur_hash: Option<String> = None;
    let mut cur_patch: Option<String> = None;
    let mut cur_matches = false;

    let flush = |hash: &Option<String>,
                 patch: &mut Option<String>,
                 matched: &mut bool,
                 out: &mut Vec<(String, String)>| {
        if *matched && let (Some(h), Some(p)) = (hash.as_ref(), patch.take()) {
            out.push((h.clone(), p));
        } else {
            *patch = None;
        }
        *matched = false;
    };

    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        if indent == 0 {
            flush(&cur_hash, &mut cur_patch, &mut cur_matches, &mut out);
            let key = trimmed.trim_end_matches(':').trim().trim_matches('"');
            if key.starts_with("PPU-") || key.starts_with("SPU-") || key.starts_with("OVL-") {
                cur_hash = Some(key.to_owned());
            } else {
                cur_hash = None;
            }
        } else if indent == 2 && cur_hash.is_some() {
            flush(&cur_hash, &mut cur_patch, &mut cur_matches, &mut out);
            if let Some(key) = trimmed.strip_suffix(':') {
                let name = key.trim().trim_matches('"').trim_matches('\'');
                if !name.is_empty() && !name.eq_ignore_ascii_case("Anchors") {
                    cur_patch = Some(name.to_owned());
                }
            }
        } else if cur_patch.is_some()
            && trimmed
                .to_ascii_uppercase()
                .replace('-', "")
                .contains(&needle)
        {
            cur_matches = true;
        }
    }
    flush(&cur_hash, &mut cur_patch, &mut cur_matches, &mut out);
    out
}

fn read_patch_config(path: &Path) -> BTreeMap<String, bool> {
    let mut map = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return map;
    };
    let mut cur_hash: Option<String> = None;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        if indent == 0 {
            if let Some(key) = trimmed.strip_suffix(':') {
                cur_hash = Some(key.trim().trim_matches('"').to_owned());
            }
        } else if let Some(ref h) = cur_hash
            && let Some((k, v)) = trimmed.split_once(':')
        {
            let name = k.trim().trim_matches('"').trim_matches('\'');
            let val = v.trim().eq_ignore_ascii_case("true");
            map.insert(format!("{h}::{name}"), val);
        }
    }
    map
}

fn set_patch_config_entry(text: &str, hash: &str, name: &str, enabled: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_hash = false;
    let mut found_hash = false;
    let mut updated = false;
    let val_str = if enabled { "true" } else { "false" };
    let escaped_name = name.replace('"', "\\\"");
    let entry_line = format!("  \"{escaped_name}\": {val_str}");

    for raw in text.lines() {
        let trimmed = raw.trim();
        let indent = raw.len() - raw.trim_start().len();
        if indent == 0 && !trimmed.is_empty() && !trimmed.starts_with('#') {
            if in_hash && !updated {
                out.push(entry_line.clone());
                updated = true;
            }
            let key = trimmed.trim_end_matches(':').trim().trim_matches('"');
            in_hash = key == hash;
            if in_hash {
                found_hash = true;
            }
            out.push(raw.to_owned());
            continue;
        }
        if in_hash
            && let Some((k, _)) = trimmed.split_once(':')
            && k.trim().trim_matches('"').trim_matches('\'') == name
        {
            out.push(entry_line.clone());
            updated = true;
            continue;
        }
        out.push(raw.to_owned());
    }
    if in_hash && !updated {
        out.push(entry_line);
    } else if !found_hash {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.push(format!("{hash}:"));
        out.push(entry_line);
    }
    let mut joined = out.join("\n");
    if !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}
