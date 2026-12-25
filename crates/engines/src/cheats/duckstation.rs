//! DuckStation native cheats & patches (`cheats/<SERIAL>.cht` and
//! `gamesettings/<SERIAL>.ini` `[Cheats]`).

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context as _, Result};

use super::{
    CheatCategory, CheatEntry, CheatListResult, GameCheatContext, RaCompatibility,
    atomic_write_text, classify_category, detect_serial,
};
use crate::cheevos::{Roots, duckstation_root};
use crate::discovery::Installation;

pub(crate) fn list(
    ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
) -> Result<CheatListResult> {
    let root = duckstation_root(install, roots);
    let serial = ctx
        .serial
        .clone()
        .or_else(|| detect_serial(ctx.rom_path.as_deref(), ctx.system.as_deref()));
    let Some(serial_str) = serial.clone() else {
        return Ok(CheatListResult {
            engine_id: "duckstation".into(),
            serial: None,
            entries: Vec::new(),
            can_update_official: false,
            can_add_custom_gecko: false,
            config_path: Some(root),
        });
    };

    let ini_path = root.join("gamesettings").join(format!("{serial_str}.ini"));
    let active = read_enabled(&ini_path);
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();

    for dir in [root.join("cheats"), root.join("resources").join("cheats")] {
        let cht = dir.join(format!("{serial_str}.cht"));
        if let Ok(text) = std::fs::read_to_string(&cht) {
            for (name, group) in parse_cht_headers(&text) {
                if seen.insert(name.clone()) {
                    let cat = classify_category(&name, group.as_deref());
                    let ra_compat = match cat {
                        CheatCategory::Widescreen | CheatCategory::Fps60 => {
                            RaCompatibility::Compatible
                        }
                        _ if ctx.ra_hardcore => RaCompatibility::DisablesHardcore,
                        _ => RaCompatibility::Unknown,
                    };
                    entries.push(CheatEntry {
                        id: name.clone(),
                        enabled: active.contains(&name),
                        name,
                        group,
                        category: cat,
                        ra_compat,
                    });
                }
            }
        }
    }

    Ok(CheatListResult {
        engine_id: "duckstation".into(),
        serial,
        entries,
        can_update_official: false,
        can_add_custom_gecko: false,
        config_path: Some(ini_path),
    })
}

pub(crate) fn toggle(
    ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
    cheat_id: &str,
    enabled: bool,
) -> Result<()> {
    let root = duckstation_root(install, roots);
    let serial = ctx
        .serial
        .clone()
        .or_else(|| detect_serial(ctx.rom_path.as_deref(), ctx.system.as_deref()))
        .context("could not detect PlayStation game serial")?;
    let ini_path = root.join("gamesettings").join(format!("{serial}.ini"));
    let mut active = read_enabled(&ini_path);
    if enabled {
        active.insert(cheat_id.to_owned());
    } else {
        active.remove(cheat_id);
    }
    let existing = std::fs::read_to_string(&ini_path).unwrap_or_default();
    let updated = rewrite_cheats_section(&existing, &active);
    atomic_write_text(&ini_path, &updated)
}

fn parse_cht_headers(text: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(inner) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let trimmed = inner.trim();
            if !trimmed.is_empty() {
                let (group, name) = match trimmed.split_once('\\') {
                    Some((g, n)) => (Some(g.trim().to_owned()), n.trim().to_owned()),
                    None => (None, trimmed.to_owned()),
                };
                out.push((name, group));
            }
        }
    }
    out
}

fn read_enabled(path: &Path) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return set;
    };
    let mut in_cheats = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_cheats = line.eq_ignore_ascii_case("[Cheats]");
            continue;
        }
        if in_cheats
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case("Enabled")
        {
            let name = v.trim();
            if !name.is_empty() {
                set.insert(name.to_owned());
            }
        }
    }
    set
}

fn rewrite_cheats_section(text: &str, active: &BTreeSet<String>) -> String {
    let mut out = Vec::new();
    let mut in_cheats = false;
    let mut wrote = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            if in_cheats {
                for name in active {
                    out.push(format!("Enabled = {name}"));
                }
                in_cheats = false;
            }
            if line.eq_ignore_ascii_case("[Cheats]") {
                in_cheats = true;
                wrote = true;
                out.push("[Cheats]".to_owned());
                continue;
            }
        }
        if in_cheats
            && line
                .split_once('=')
                .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("Enabled"))
        {
            continue;
        }
        out.push(raw.to_owned());
    }
    if in_cheats {
        for name in active {
            out.push(format!("Enabled = {name}"));
        }
    } else if !wrote {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.push("[Cheats]".to_owned());
        for name in active {
            out.push(format!("Enabled = {name}"));
        }
    }
    let mut joined = out.join("\n");
    if !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}
