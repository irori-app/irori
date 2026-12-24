//! PPSSPP native CWCheat support (`PSP/Cheats/<SERIAL>.ini`, fallback import
//! from `PSP/Cheats/cheat.db`), toggling `_C0` / `_C1` markers and enabling
//! `[General] EnableCheats = True` in `PSP/SYSTEM/ppsspp.ini` when active.

use anyhow::{Context as _, Result};

use super::{
    CheatCategory, CheatEntry, CheatListResult, GameCheatContext, RaCompatibility,
    atomic_write_text, classify_category, detect_serial,
};
use crate::cheevos::{Roots, ppsspp_root, set_ini};
use crate::discovery::Installation;

pub(crate) fn list(
    ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
) -> Result<CheatListResult> {
    let root = ppsspp_root(install, roots);
    let serial = ctx
        .serial
        .clone()
        .or_else(|| detect_serial(ctx.rom_path.as_deref(), ctx.system.as_deref()));
    let Some(serial_str) = serial.clone() else {
        return Ok(CheatListResult {
            engine_id: "ppsspp".into(),
            serial: None,
            entries: Vec::new(),
            can_update_official: false,
            can_add_custom_gecko: false,
            config_path: Some(root),
        });
    };
    let clean = serial_str.to_ascii_uppercase().replace('-', "");
    let cheat_ini = root.join("PSP").join("Cheats").join(format!("{clean}.ini"));
    let text = if cheat_ini.is_file() {
        std::fs::read_to_string(&cheat_ini).unwrap_or_default()
    } else {
        extract_from_cheat_db(&root.join("PSP").join("Cheats").join("cheat.db"), &clean)
            .unwrap_or_default()
    };

    let entries = parse_cwcheat(&text, ctx.ra_hardcore);
    Ok(CheatListResult {
        engine_id: "ppsspp".into(),
        serial: Some(clean),
        entries,
        can_update_official: false,
        can_add_custom_gecko: false,
        config_path: Some(cheat_ini),
    })
}

pub(crate) fn toggle(
    ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
    cheat_id: &str,
    enabled: bool,
) -> Result<()> {
    let root = ppsspp_root(install, roots);
    let serial = ctx
        .serial
        .clone()
        .or_else(|| detect_serial(ctx.rom_path.as_deref(), ctx.system.as_deref()))
        .context("could not detect PSP game serial")?;
    let clean = serial.to_ascii_uppercase().replace('-', "");
    let cheat_ini = root.join("PSP").join("Cheats").join(format!("{clean}.ini"));
    let source = if cheat_ini.is_file() {
        std::fs::read_to_string(&cheat_ini).unwrap_or_default()
    } else {
        extract_from_cheat_db(&root.join("PSP").join("Cheats").join("cheat.db"), &clean)
            .unwrap_or_default()
    };

    let mut out = Vec::new();
    let mut idx: usize = 0;
    let mut any_enabled = false;
    for raw in source.lines() {
        let trimmed = raw.trim_start();
        if let Some(rest) = trimmed
            .strip_prefix("_C0")
            .or_else(|| trimmed.strip_prefix("_C1"))
            .or_else(|| trimmed.strip_prefix("_C2"))
        {
            let name = rest.trim();
            let id = format!("{idx}:{name}");
            let next_on = if id == cheat_id {
                enabled
            } else {
                trimmed.starts_with("_C1") || trimmed.starts_with("_C2")
            };
            if next_on {
                any_enabled = true;
            }
            let prefix = if next_on { "_C1" } else { "_C0" };
            out.push(format!("{prefix} {name}"));
            idx += 1;
        } else {
            out.push(raw.to_owned());
        }
    }
    let mut joined = out.join("\n");
    if !joined.ends_with('\n') {
        joined.push('\n');
    }
    atomic_write_text(&cheat_ini, &joined)?;

    if any_enabled {
        let ppsspp_ini = root.join("PSP").join("SYSTEM").join("ppsspp.ini");
        let existing = std::fs::read_to_string(&ppsspp_ini).unwrap_or_default();
        let updated = set_ini(&existing, "General", &[("EnableCheats", "True".into())]);
        atomic_write_text(&ppsspp_ini, &updated)?;
    }
    Ok(())
}

fn parse_cwcheat(text: &str, hardcore: bool) -> Vec<CheatEntry> {
    let mut out = Vec::new();
    let mut idx: usize = 0;
    for raw in text.lines() {
        let trimmed = raw.trim_start();
        let (enabled, rest) = if let Some(r) = trimmed.strip_prefix("_C0") {
            (false, r)
        } else if let Some(r) = trimmed
            .strip_prefix("_C1")
            .or_else(|| trimmed.strip_prefix("_C2"))
        {
            (true, r)
        } else {
            continue;
        };
        let name = rest.trim().to_owned();
        if name.is_empty() {
            idx += 1;
            continue;
        }
        let cat = classify_category(&name, None);
        let ra_compat = match cat {
            CheatCategory::Fps60 | CheatCategory::Widescreen => RaCompatibility::Compatible,
            _ if hardcore => RaCompatibility::DisablesHardcore,
            _ => RaCompatibility::Unknown,
        };
        out.push(CheatEntry {
            id: format!("{idx}:{name}"),
            name,
            group: None,
            category: cat,
            enabled,
            ra_compat,
        });
        idx += 1;
    }
    out
}

fn extract_from_cheat_db(db_path: &std::path::Path, serial: &str) -> Option<String> {
    let text = std::fs::read_to_string(db_path).ok()?;
    let mut lines = Vec::new();
    let mut capturing = false;
    for raw in text.lines() {
        if let Some(rest) = raw.trim_start().strip_prefix("_S") {
            let id = rest.trim().to_ascii_uppercase().replace('-', "");
            if id == serial {
                capturing = true;
                lines.push(raw.to_owned());
            } else if capturing {
                break;
            }
        } else if capturing {
            lines.push(raw.to_owned());
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}
