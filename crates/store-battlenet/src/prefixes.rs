// SPDX-License-Identifier: GPL-3.0-or-later
//! Wine and Proton prefix discovery for Battle.net local adoption and delegated
//! client lookup.
//!
//! Performs strictly O(1) `product.db` existence probes against known Wine,
//! Irori, Lutris, Heroic, Bottles, Faugus, and Steam `compatdata` prefix roots
//! (zero recursive filesystem walks).

use std::fs;
use std::path::{Path, PathBuf};

use irori_battlenet_api::detect::AGENT_PRODUCT_DB_REL;
use irori_battlenet_api::product_config::find_case_insensitive;

/// Infer the enclosing Wine or Proton prefix root from any path beneath
/// `<prefix>/drive_c/...` or `<prefix>/pfx/drive_c/...`.
pub(crate) fn infer_wine_prefix_from_path(path: &Path) -> Option<PathBuf> {
    for ancestor in path.ancestors() {
        if ancestor
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("drive_c"))
            && let Some(parent) = ancestor.parent()
        {
            if parent
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("pfx"))
                && let Some(top) = parent.parent()
            {
                return Some(top.to_path_buf());
            }
            return Some(parent.to_path_buf());
        }
    }
    None
}

/// Fast O(1) probe: whether `prefix` (standard Wine `drive_c` or Proton
/// `pfx/drive_c`) contains a Battle.net Agent `product.db`.
pub(crate) fn has_battlenet_agent_db(prefix: &Path) -> bool {
    for drive in [prefix.join("drive_c"), prefix.join("pfx").join("drive_c")] {
        if !drive.is_dir() {
            continue;
        }
        let program_data = find_case_insensitive(&drive, Path::new("ProgramData"));
        if find_case_insensitive(&program_data, Path::new(AGENT_PRODUCT_DB_REL)).is_file() {
            return true;
        }
    }
    false
}

/// Read any Battle.net prefix configured in `store-launchers` (`launchers.json`)
/// so enabling native Battle.net adopts prefixes previously set up there.
pub(crate) fn read_launchers_bnet_prefix(file: &Path) -> Option<PathBuf> {
    let bytes = fs::read(file).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let raw = val
        .get("setups")?
        .get("battlenet")?
        .get("prefix")?
        .as_str()?
        .trim();
    (!raw.is_empty()).then(|| irori_core::paths::expand_home(raw))
}

/// Discover external Linux Wine/Proton prefixes under `home` that contain a
/// Battle.net Agent `product.db` (default Wine, Lutris, Heroic, Bottles,
/// Faugus, and Steam non-Steam `compatdata`).
pub(crate) fn discover_external_wine_prefixes(home: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut maybe_add = |candidate: PathBuf| {
        if candidate.is_dir() && !found.contains(&candidate) && has_battlenet_agent_db(&candidate) {
            found.push(candidate);
        }
    };

    for rel in [
        ".wine",
        "Games/battlenet",
        "Games/battle-net",
        "Games/Heroic/Prefixes/default/Battle.net",
        "Games/Heroic/Prefixes/Battle.net",
    ] {
        maybe_add(home.join(rel));
    }

    for parent_rel in [
        ".local/share/bottles/bottles",
        ".var/app/com.usebottles.bottles/data/bottles/bottles",
        "Faugus",
        ".local/share/Steam/steamapps/compatdata",
        ".steam/steam/steamapps/compatdata",
        ".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps/compatdata",
    ] {
        let parent = home.join(parent_rel);
        let Ok(entries) = fs::read_dir(&parent) else {
            continue;
        };
        for entry in entries.flatten() {
            maybe_add(entry.path());
        }
    }

    for lutris_rel in [
        ".config/lutris/games",
        ".var/app/net.lutris.Lutris/config/lutris/games",
    ] {
        for prefix in lutris_yaml_prefixes(&home.join(lutris_rel), home) {
            maybe_add(prefix);
        }
    }

    found
}

fn lutris_yaml_prefixes(dir: &Path, home: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let is_yaml = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("yml") || e.eq_ignore_ascii_case("yaml"));
        if !is_yaml || !path.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for line in text.lines() {
            let trimmed = line.trim();
            let Some(raw) = trimmed.strip_prefix("prefix:") else {
                continue;
            };
            let unquoted = raw.trim().trim_matches(['"', '\'']).trim();
            if unquoted.is_empty() {
                continue;
            }
            let resolved = if let Some(rest) = unquoted.strip_prefix("~/") {
                home.join(rest)
            } else {
                PathBuf::from(unquoted)
            };
            if resolved.is_absolute() && !out.contains(&resolved) {
                out.push(resolved);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_agent_db(prefix: &Path, proton: bool) {
        let rel = if proton {
            "pfx/drive_c/ProgramData/Battle.net/Agent/product.db"
        } else {
            "drive_c/ProgramData/Battle.net/Agent/product.db"
        };
        let path = prefix.join(rel);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(&path, b"").expect("write");
    }

    #[test]
    fn infers_wine_and_proton_prefix_roots_from_nested_paths() {
        let wine_game = Path::new("/home/u/Games/battlenet/drive_c/Program Files (x86)/Diablo IV");
        assert_eq!(
            infer_wine_prefix_from_path(wine_game),
            Some(PathBuf::from("/home/u/Games/battlenet"))
        );

        let proton_game = Path::new(
            "/home/u/.local/share/Steam/steamapps/compatdata/123456/pfx/drive_c/Games/WoW",
        );
        assert_eq!(
            infer_wine_prefix_from_path(proton_game),
            Some(PathBuf::from(
                "/home/u/.local/share/Steam/steamapps/compatdata/123456"
            ))
        );

        assert_eq!(infer_wine_prefix_from_path(Path::new("/games/WoW")), None);
    }

    #[test]
    fn discovers_external_prefixes_across_lutris_bottles_heroic_and_steam() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let home = tmp.path();

        let lutris_custom = home.join("custom-lutris/bnet");
        write_agent_db(&lutris_custom, false);
        let lutris_cfg = home.join(".config/lutris/games");
        fs::create_dir_all(&lutris_cfg).expect("mkdir lutris");
        fs::write(
            lutris_cfg.join("battlenet-123.yml"),
            format!("game:\n  prefix: '{}'\n", lutris_custom.display()),
        )
        .expect("write lutris yml");

        let bottle = home.join(".var/app/com.usebottles.bottles/data/bottles/bottles/Blizzard");
        write_agent_db(&bottle, false);

        let steam_pfx = home.join(".local/share/Steam/steamapps/compatdata/3999111222");
        write_agent_db(&steam_pfx, true);

        let empty_bottle = home.join(".local/share/bottles/bottles/OtherGame");
        fs::create_dir_all(empty_bottle.join("drive_c")).expect("mkdir empty");

        let found = discover_external_wine_prefixes(home);
        assert!(found.contains(&lutris_custom), "missing lutris: {found:?}");
        assert!(found.contains(&bottle), "missing bottle: {found:?}");
        assert!(found.contains(&steam_pfx), "missing steam: {found:?}");
        assert!(!found.contains(&empty_bottle));
    }
}
