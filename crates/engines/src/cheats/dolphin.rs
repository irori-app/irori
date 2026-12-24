//! Dolphin native Gecko codes (`GameSettings/<GAMEID>.ini` `[Gecko]`,
//! `[Gecko_Enabled]`, `[Gecko_Disabled]`), custom Gecko validation/addition,
//! and RetroAchievements patch allowlist hints.

use std::collections::BTreeSet;
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};

use super::{
    CheatCategory, CheatEntry, CheatListResult, GameCheatContext, RaCompatibility,
    atomic_write_text, classify_category, detect_serial,
};
use crate::cheevos::{Roots, dolphin_user_root};
use crate::discovery::Installation;

pub(crate) fn list(
    ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
) -> Result<CheatListResult> {
    let serial = ctx
        .serial
        .clone()
        .or_else(|| detect_serial(ctx.rom_path.as_deref(), ctx.system.as_deref()));
    let Some(game_id) = serial.clone() else {
        return Ok(CheatListResult {
            engine_id: "dolphin".into(),
            serial: None,
            entries: Vec::new(),
            can_update_official: false,
            can_add_custom_gecko: false,
            config_path: None,
        });
    };
    let ini_path = dolphin_gamesettings_ini(install, roots, &game_id);
    let text = std::fs::read_to_string(&ini_path).unwrap_or_default();
    let parsed = parse_gecko_ini(&text);

    let entries = parsed
        .names
        .into_iter()
        .map(|name| {
            let enabled = parsed.enabled.contains(&name) && !parsed.disabled.contains(&name);
            let cat = classify_category(&name, None);
            let ra_compat = ra_compat_dolphin(&name, cat, ctx.ra_hardcore);
            CheatEntry {
                id: name.clone(),
                name,
                group: None,
                category: cat,
                enabled,
                ra_compat,
            }
        })
        .collect();

    Ok(CheatListResult {
        engine_id: "dolphin".into(),
        serial,
        entries,
        can_update_official: false,
        can_add_custom_gecko: true,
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
    let game_id = ctx
        .serial
        .clone()
        .or_else(|| detect_serial(ctx.rom_path.as_deref(), ctx.system.as_deref()))
        .context("could not detect GameCube / Wii GameID")?;
    let ini_path = dolphin_gamesettings_ini(install, roots, &game_id);
    let existing = std::fs::read_to_string(&ini_path).unwrap_or_default();
    let mut parsed = parse_gecko_ini(&existing);
    if enabled {
        parsed.enabled.insert(cheat_id.to_owned());
        parsed.disabled.remove(cheat_id);
    } else {
        parsed.enabled.remove(cheat_id);
        parsed.disabled.insert(cheat_id.to_owned());
    }
    let updated = rewrite_gecko_sections(&existing, &parsed.enabled, &parsed.disabled, None);
    atomic_write_text(&ini_path, &updated)
}

pub(crate) fn add_custom_gecko(
    ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
    name: &str,
    code: &str,
) -> Result<()> {
    let clean_name = name.trim().trim_start_matches('$').trim();
    if clean_name.is_empty() {
        bail!("Gecko code name cannot be empty");
    }
    let lines = validate_gecko_code(code)?;
    let game_id = ctx
        .serial
        .clone()
        .or_else(|| detect_serial(ctx.rom_path.as_deref(), ctx.system.as_deref()))
        .context("could not detect GameCube / Wii GameID")?;
    let ini_path = dolphin_gamesettings_ini(install, roots, &game_id);
    let existing = std::fs::read_to_string(&ini_path).unwrap_or_default();
    let mut parsed = parse_gecko_ini(&existing);
    parsed.enabled.insert(clean_name.to_owned());
    parsed.disabled.remove(clean_name);
    let updated = rewrite_gecko_sections(
        &existing,
        &parsed.enabled,
        &parsed.disabled,
        Some((clean_name, &lines)),
    );
    atomic_write_text(&ini_path, &updated)
}

/// Validate Gecko hex pairs (`XXXXXXXX YYYYYYYY` per line).
pub fn validate_gecko_code(code: &str) -> Result<Vec<String>> {
    let mut pairs = Vec::new();
    for (idx, raw) in code.lines().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') || trimmed.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() != 2
            || parts[0].len() != 8
            || parts[1].len() != 8
            || !parts[0].chars().all(|c| c.is_ascii_hexdigit())
            || !parts[1].chars().all(|c| c.is_ascii_hexdigit())
        {
            bail!(
                "invalid Gecko code on line {} (expected 8-hex-digit pairs like '04123456 3F800000')",
                idx + 1
            );
        }
        pairs.push(format!(
            "{} {}",
            parts[0].to_ascii_uppercase(),
            parts[1].to_ascii_uppercase()
        ));
    }
    if pairs.is_empty() {
        bail!("Gecko code must contain at least one hex pair");
    }
    Ok(pairs)
}

fn ra_compat_dolphin(name: &str, cat: CheatCategory, hardcore: bool) -> RaCompatibility {
    let lower = name.to_ascii_lowercase();
    let allowlisted = matches!(cat, CheatCategory::Widescreen | CheatCategory::Fps60)
        || lower.contains("progressive")
        || lower.contains("disable bloom")
        || lower.contains("deflicker")
        || lower.contains("camera")
        || lower.contains("invert");
    if allowlisted {
        RaCompatibility::Compatible
    } else if hardcore {
        RaCompatibility::DisablesHardcore
    } else {
        RaCompatibility::Unknown
    }
}

fn dolphin_gamesettings_ini(install: &Installation, roots: &Roots, game_id: &str) -> PathBuf {
    let dir = dolphin_user_root(install, roots).join("GameSettings");
    let upper = game_id.to_ascii_uppercase();
    let full = dir.join(format!("{upper}.ini"));
    if full.is_file() {
        return full;
    }
    if upper.len() >= 3 {
        let prefix: String = upper.chars().take(3).collect();
        let short = dir.join(format!("{prefix}.ini"));
        if short.is_file() {
            return short;
        }
    }
    full
}

struct GeckoIni {
    names: Vec<String>,
    enabled: BTreeSet<String>,
    disabled: BTreeSet<String>,
}

fn parse_gecko_ini(text: &str) -> GeckoIni {
    let mut names = Vec::new();
    let mut seen = BTreeSet::new();
    let mut enabled = BTreeSet::new();
    let mut disabled = BTreeSet::new();
    let mut section = "";

    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line;
            continue;
        }
        if let Some(rest) = line.strip_prefix('$') {
            let name = rest.trim().to_owned();
            if name.is_empty() {
                continue;
            }
            if section.eq_ignore_ascii_case("[Gecko]") && seen.insert(name.clone()) {
                names.push(name);
            } else if section.eq_ignore_ascii_case("[Gecko_Enabled]") {
                enabled.insert(name.clone());
                if seen.insert(name.clone()) {
                    names.push(name);
                }
            } else if section.eq_ignore_ascii_case("[Gecko_Disabled]") {
                disabled.insert(name);
            }
        }
    }
    GeckoIni {
        names,
        enabled,
        disabled,
    }
}

fn rewrite_gecko_sections(
    text: &str,
    enabled: &BTreeSet<String>,
    disabled: &BTreeSet<String>,
    append_gecko: Option<(&str, &[String])>,
) -> String {
    let mut out = Vec::new();
    let mut section = "";
    let mut saw_gecko = false;
    let mut skip_section = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            if section.eq_ignore_ascii_case("[Gecko]")
                && let Some((name, pairs)) = append_gecko
            {
                out.push(format!("${name}"));
                out.extend(pairs.iter().cloned());
            }
            section = line;
            if section.eq_ignore_ascii_case("[Gecko]") {
                saw_gecko = true;
                skip_section = false;
                out.push(raw.to_owned());
                continue;
            }
            if section.eq_ignore_ascii_case("[Gecko_Enabled]")
                || section.eq_ignore_ascii_case("[Gecko_Disabled]")
            {
                skip_section = true;
                continue;
            }
            skip_section = false;
        }
        if !skip_section {
            out.push(raw.to_owned());
        }
    }

    if section.eq_ignore_ascii_case("[Gecko]")
        && let Some((name, pairs)) = append_gecko
    {
        out.push(format!("${name}"));
        out.extend(pairs.iter().cloned());
    } else if !saw_gecko && let Some((name, pairs)) = append_gecko {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.push("[Gecko]".to_owned());
        out.push(format!("${name}"));
        out.extend(pairs.iter().cloned());
    }

    if !enabled.is_empty() {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.push("[Gecko_Enabled]".to_owned());
        for name in enabled {
            out.push(format!("${name}"));
        }
    }
    if !disabled.is_empty() {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.push("[Gecko_Disabled]".to_owned());
        for name in disabled {
            out.push(format!("${name}"));
        }
    }

    let mut joined = out.join("\n");
    if !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}
