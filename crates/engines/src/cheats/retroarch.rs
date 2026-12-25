//! RetroArch native `.cht` parser and atomic `cheat{N}_enable` toggler.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use super::{
    CheatEntry, CheatListResult, GameCheatContext, RaCompatibility, atomic_write_text,
    classify_category,
};
use crate::cheevos::Roots;
use crate::discovery::Installation;

pub(crate) fn list(
    ctx: &GameCheatContext,
    _install: &Installation,
    roots: &Roots,
) -> Result<CheatListResult> {
    let cht = locate_cht(&roots.retroarch_home, ctx);
    let Some(cht_path) = cht else {
        return Ok(CheatListResult {
            engine_id: "retroarch".into(),
            serial: None,
            entries: Vec::new(),
            can_update_official: false,
            can_add_custom_gecko: false,
            config_path: Some(roots.retroarch_home.join("cheats")),
        });
    };

    let text = std::fs::read_to_string(&cht_path).unwrap_or_default();
    let entries = parse_cht(&text, ctx.ra_hardcore);
    Ok(CheatListResult {
        engine_id: "retroarch".into(),
        serial: None,
        entries,
        can_update_official: false,
        can_add_custom_gecko: false,
        config_path: Some(cht_path),
    })
}

pub(crate) fn toggle(
    ctx: &GameCheatContext,
    _install: &Installation,
    roots: &Roots,
    cheat_id: &str,
    enabled: bool,
) -> Result<()> {
    let idx: usize = cheat_id.parse().context("invalid RetroArch cheat index")?;
    let cht_path = locate_cht(&roots.retroarch_home, ctx)
        .context("no RetroArch .cht file found for this game")?;
    let text = std::fs::read_to_string(&cht_path)
        .with_context(|| format!("reading {}", cht_path.display()))?;
    let key = format!("cheat{idx}_enable");
    let val = if enabled { "\"true\"" } else { "\"false\"" };

    let mut out = Vec::new();
    let mut replaced = false;
    for raw in text.lines() {
        if let Some((k, _)) = raw.split_once('=')
            && k.trim().eq_ignore_ascii_case(&key)
        {
            out.push(format!("{key} = {val}"));
            replaced = true;
            continue;
        }
        out.push(raw.to_owned());
    }
    if !replaced {
        out.push(format!("{key} = {val}"));
    }
    let mut joined = out.join("\n");
    if !joined.ends_with('\n') {
        joined.push('\n');
    }
    atomic_write_text(&cht_path, &joined)
}

fn locate_cht(ra_home: &Path, ctx: &GameCheatContext) -> Option<PathBuf> {
    let cheats_dir = ra_home.join("cheats");
    if !cheats_dir.is_dir() {
        return None;
    }
    let stem = ctx
        .rom_path
        .as_deref()
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .unwrap_or(&ctx.title);
    let want = format!("{}.cht", stem.to_ascii_lowercase());

    let direct = cheats_dir.join(format!("{stem}.cht"));
    if direct.is_file() {
        return Some(direct);
    }
    // Check 1-level subdirectories (core / system folders inside `cheats/`).
    if let Ok(rd) = std::fs::read_dir(&cheats_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase() == want)
            {
                return Some(p);
            }
            if p.is_dir()
                && let Ok(sub) = std::fs::read_dir(&p)
            {
                for sub_ent in sub.flatten() {
                    let sp = sub_ent.path();
                    if sp.is_file()
                        && sp
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.to_ascii_lowercase() == want)
                    {
                        return Some(sp);
                    }
                }
            }
        }
    }
    None
}

fn parse_cht(text: &str, hardcore: bool) -> Vec<CheatEntry> {
    let mut descs: BTreeMap<usize, String> = BTreeMap::new();
    let mut enables: BTreeMap<usize, bool> = BTreeMap::new();

    for raw in text.lines() {
        let Some((k, v)) = raw.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim();
        if let Some(rest) = key.strip_prefix("cheat") {
            if let Some(idx_str) = rest.strip_suffix("_desc")
                && let Ok(idx) = idx_str.parse::<usize>()
            {
                descs.insert(idx, val.to_owned());
            } else if let Some(idx_str) = rest.strip_suffix("_enable")
                && let Ok(idx) = idx_str.parse::<usize>()
            {
                enables.insert(idx, val.eq_ignore_ascii_case("true"));
            }
        }
    }

    descs
        .into_iter()
        .map(|(idx, name)| {
            let enabled = enables.get(&idx).copied().unwrap_or(false);
            let cat = classify_category(&name, None);
            let ra_compat = if hardcore {
                RaCompatibility::DisablesHardcore
            } else {
                RaCompatibility::Unknown
            };
            CheatEntry {
                id: idx.to_string(),
                name,
                group: None,
                category: cat,
                enabled,
                ra_compat,
            }
        })
        .collect()
}
