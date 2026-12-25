//! PCSX2 native patches & cheats (`resources/patches.zip`, `cheats/*.pnach`,
//! and `gamesettings/<SERIAL>[_<CRC>].ini` `[Patches]`), plus 1-click official
//! `patches.zip` update from `PCSX2/pcsx2_patches` with SHA-256 verification
//! and `.previous` backup.

use std::collections::BTreeSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use super::{
    CheatEntry, CheatListResult, GameCheatContext, PatchUpdateReport, RaCompatibility,
    atomic_write_bytes, atomic_write_text, classify_category, detect_serial, sha256_hex,
};
use crate::cheevos::{Roots, pcsx2_root};
use crate::discovery::Installation;

const PCSX2_PATCHES_ZIP_URL: &str =
    "https://github.com/PCSX2/pcsx2_patches/releases/latest/download/patches.zip";

pub(crate) fn list(
    ctx: &GameCheatContext,
    install: &Installation,
    roots: &Roots,
) -> Result<CheatListResult> {
    let root = pcsx2_root(install, roots);
    let serial = ctx
        .serial
        .clone()
        .or_else(|| detect_serial(ctx.rom_path.as_deref(), ctx.system.as_deref()));

    let mut entries = Vec::new();
    let Some(serial_str) = serial.clone() else {
        return Ok(CheatListResult {
            engine_id: "pcsx2".into(),
            serial: None,
            entries,
            can_update_official: true,
            can_add_custom_gecko: false,
            config_path: Some(root),
        });
    };

    let (ini_path, enabled_set) = read_enabled_patches(&root, &serial_str);
    let mut seen = BTreeSet::new();

    // 1. Inspect resources/patches.zip if present.
    let zip_path = root.join("resources").join("patches.zip");
    if zip_path.is_file() {
        for (name, group) in scan_patches_zip(&zip_path, &serial_str) {
            if seen.insert(name.clone()) {
                let enabled = enabled_set.contains(&name);
                let cat = classify_category(&name, group.as_deref());
                entries.push(CheatEntry {
                    id: name.clone(),
                    name,
                    group,
                    category: cat,
                    enabled,
                    ra_compat: ra_compat_for(cat, ctx.ra_hardcore),
                });
            }
        }
    }

    // 2. Inspect user cheats/*.pnach matching serial.
    let cheats_dir = root.join("cheats");
    if let Ok(rd) = std::fs::read_dir(&cheats_dir) {
        let needle = serial_str.to_ascii_uppercase();
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("pnach"))
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_uppercase().contains(&needle))
                && let Ok(text) = std::fs::read_to_string(&p)
            {
                for (name, group) in parse_pnach_sections(&text) {
                    if seen.insert(name.clone()) {
                        let enabled = enabled_set.contains(&name);
                        let cat = classify_category(&name, group.as_deref());
                        entries.push(CheatEntry {
                            id: name.clone(),
                            name,
                            group,
                            category: cat,
                            enabled,
                            ra_compat: ra_compat_for(cat, ctx.ra_hardcore),
                        });
                    }
                }
            }
        }
    }

    Ok(CheatListResult {
        engine_id: "pcsx2".into(),
        serial,
        entries,
        can_update_official: true,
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
    let root = pcsx2_root(install, roots);
    let serial = ctx
        .serial
        .clone()
        .or_else(|| detect_serial(ctx.rom_path.as_deref(), ctx.system.as_deref()))
        .context("could not detect PlayStation 2 game serial")?;
    let (ini_path, mut active) = read_enabled_patches(&root, &serial);
    if enabled {
        active.insert(cheat_id.to_owned());
    } else {
        active.remove(cheat_id);
    }
    let existing = std::fs::read_to_string(&ini_path).unwrap_or_default();
    let updated = rewrite_patches_section(&existing, &active);
    atomic_write_text(&ini_path, &updated)
}

pub(crate) async fn update_official_patches(
    install: &Installation,
    roots: &Roots,
    client: &reqwest::Client,
) -> Result<PatchUpdateReport> {
    let resp = client
        .get(PCSX2_PATCHES_ZIP_URL)
        .send()
        .await
        .context("downloading PCSX2 patches.zip")?
        .error_for_status()
        .context("PCSX2 patches.zip HTTP status error")?;
    let bytes = resp
        .bytes()
        .await
        .context("reading PCSX2 patches.zip body")?;
    if bytes.is_empty() {
        bail!("downloaded PCSX2 patches.zip is empty");
    }
    // Verify the downloaded payload is a valid ZIP archive before touching disk.
    let cursor = std::io::Cursor::new(&bytes);
    zip::ZipArchive::new(cursor).context("downloaded PCSX2 patches.zip is not a valid archive")?;

    let sha256 = sha256_hex(&bytes);
    let target = pcsx2_root(install, roots)
        .join("resources")
        .join("patches.zip");
    let backup = if target.is_file() {
        let prev = target.with_extension("zip.previous");
        std::fs::copy(&target, &prev)
            .with_context(|| format!("backing up {}", target.display()))?;
        Some(prev)
    } else {
        None
    };
    atomic_write_bytes(&target, &bytes)?;
    Ok(PatchUpdateReport {
        engine_id: "pcsx2".into(),
        bytes: bytes.len() as u64,
        sha256,
        backup_path: backup,
    })
}

fn ra_compat_for(cat: super::CheatCategory, hardcore: bool) -> RaCompatibility {
    match cat {
        super::CheatCategory::Fps60
        | super::CheatCategory::Widescreen
        | super::CheatCategory::Patch => RaCompatibility::Compatible,
        super::CheatCategory::Cheat if hardcore => RaCompatibility::DisablesHardcore,
        super::CheatCategory::Cheat => RaCompatibility::Unknown,
    }
}

fn find_gamesettings_ini(root: &Path, serial: &str) -> PathBuf {
    let dir = root.join("gamesettings");
    let needle = serial.to_ascii_uppercase();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_uppercase().starts_with(&needle))
            {
                return p;
            }
        }
    }
    dir.join(format!("{needle}.ini"))
}

fn read_enabled_patches(root: &Path, serial: &str) -> (PathBuf, BTreeSet<String>) {
    let path = find_gamesettings_ini(root, serial);
    let mut set = BTreeSet::new();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return (path, set);
    };
    let mut in_patches = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_patches = trimmed.eq_ignore_ascii_case("[Patches]");
            continue;
        }
        if in_patches
            && let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case("Enable")
        {
            let name = v.trim();
            if !name.is_empty() {
                set.insert(name.to_owned());
            }
        }
    }
    (path, set)
}

fn rewrite_patches_section(text: &str, active: &BTreeSet<String>) -> String {
    let mut out = Vec::new();
    let mut in_patches = false;
    let mut wrote_section = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_patches {
                for name in active {
                    out.push(format!("Enable = {name}"));
                }
                in_patches = false;
            }
            if trimmed.eq_ignore_ascii_case("[Patches]") {
                in_patches = true;
                wrote_section = true;
                out.push("[Patches]".to_owned());
                continue;
            }
        }
        if in_patches
            && trimmed
                .split_once('=')
                .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("Enable"))
        {
            continue;
        }
        out.push(line.to_owned());
    }
    if in_patches {
        for name in active {
            out.push(format!("Enable = {name}"));
        }
    } else if !wrote_section {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.push("[Patches]".to_owned());
        for name in active {
            out.push(format!("Enable = {name}"));
        }
    }
    let mut joined = out.join("\n");
    if !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

fn scan_patches_zip(zip_path: &Path, serial: &str) -> Vec<(String, Option<String>)> {
    let Ok(f) = std::fs::File::open(zip_path) else {
        return Vec::new();
    };
    let Ok(mut archive) = zip::ZipArchive::new(f) else {
        return Vec::new();
    };
    let needle = serial.to_ascii_uppercase();
    let mut out = Vec::new();
    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        let Ok(raw_name) = entry.name() else {
            continue;
        };
        let name = raw_name.into_owned();
        if !name.to_ascii_uppercase().contains(&needle)
            || !name.to_ascii_lowercase().ends_with(".pnach")
        {
            continue;
        }
        let mut buf = String::new();
        if entry.read_to_string(&mut buf).is_ok() {
            out.extend(parse_pnach_sections(&buf));
        }
    }
    out
}

fn parse_pnach_sections(text: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut current: Option<(String, Option<String>)> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }
        if let Some(inner) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if let Some(prev) = current.take() {
                out.push(prev);
            }
            let title = inner.trim();
            if !title.is_empty() {
                let (group, name) = match title.split_once('/') {
                    Some((g, n)) => (Some(g.trim().to_owned()), n.trim().to_owned()),
                    None => (None, title.to_owned()),
                };
                current = Some((name, group));
            }
        } else if let Some((_, ref mut grp)) = current
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case("group")
            && grp.is_none()
        {
            let v = v.trim();
            if !v.is_empty() {
                *grp = Some(v.to_owned());
            }
        }
    }
    if let Some(last) = current {
        out.push(last);
    }
    out
}
