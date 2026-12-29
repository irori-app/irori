//! Standalone emulator save-path resolvers (single-file, per-game folder,
//! and shared memory-card container detection).

use std::path::{Path, PathBuf};

use crate::cheats::detect_serial;
use crate::cheevos::{
    Roots, dolphin_config, dolphin_user_root, duckstation_root, pcsx2_root, ppsspp_root, rpcs3_root,
};
use crate::discovery::{Installation, Origin};
use crate::host::Os;

use super::{
    ResolveSaveInput, SaveTarget, SaveTargetKind, StateFileKind, effective_stem, unsupported,
};

const N64_SAVE_EXTS: &[&str] = &["eep", "sra", "fla", "mpk", "sav", "srm"];
const GB_SAVE_EXTS: &[&str] = &["sav", "srm", "rtc"];
const NDS_SAVE_EXTS: &[&str] = &["sav", "dsv", "srm"];
const ARES_SAVE_EXTS: &[&str] = &["sav", "srm", "eep", "sra", "fla", "ram", "brm"];
const JAGUAR_SAVE_EXTS: &[&str] = &["sav", "eep", "srm"];
const SATURN_SAVE_EXTS: &[&str] = &["bup", "sav", "srm", "ram"];

struct SimpleSpec {
    engine_id: &'static str,
    saves_sub: &'static str,
    states_sub: Option<&'static str>,
    extensions: &'static [&'static str],
    default_ext: &'static str,
    state_kind: StateFileKind,
}

pub(super) fn resolve_standalone(
    engine_id: &str,
    input: &ResolveSaveInput<'_>,
    roots: &Roots,
    core: Option<String>,
    stem: String,
) -> SaveTarget {
    match engine_id {
        "mgba" => resolve_simple(
            &SimpleSpec {
                engine_id: "mgba",
                saves_sub: "saves",
                states_sub: Some("states"),
                extensions: GB_SAVE_EXTS,
                default_ext: "sav",
                state_kind: StateFileKind::Mgba,
            },
            input,
            roots,
            stem,
        ),
        "melonds" => resolve_simple(
            &SimpleSpec {
                engine_id: "melonds",
                saves_sub: "saves",
                states_sub: Some("states"),
                extensions: NDS_SAVE_EXTS,
                default_ext: "sav",
                state_kind: StateFileKind::Melonds,
            },
            input,
            roots,
            stem,
        ),
        "sameboy" => resolve_simple(
            &SimpleSpec {
                engine_id: "sameboy",
                saves_sub: "saves",
                states_sub: Some("states"),
                extensions: GB_SAVE_EXTS,
                default_ext: "sav",
                state_kind: StateFileKind::Sameboy,
            },
            input,
            roots,
            stem,
        ),
        "gopher64" => resolve_simple(
            &SimpleSpec {
                engine_id: "gopher64",
                saves_sub: "saves",
                states_sub: Some("states"),
                extensions: N64_SAVE_EXTS,
                default_ext: "eep",
                state_kind: StateFileKind::N64Slot,
            },
            input,
            roots,
            stem,
        ),
        "rmg" => resolve_simple(
            &SimpleSpec {
                engine_id: "rmg",
                saves_sub: "Save/Game",
                states_sub: Some("Save/State"),
                extensions: N64_SAVE_EXTS,
                default_ext: "eep",
                state_kind: StateFileKind::N64Slot,
            },
            input,
            roots,
            stem,
        ),
        "ares" => resolve_ares(input, roots, stem),
        "bigpemu" => resolve_simple(
            &SimpleSpec {
                engine_id: "bigpemu",
                saves_sub: "Saves",
                states_sub: None,
                extensions: JAGUAR_SAVE_EXTS,
                default_ext: "sav",
                state_kind: StateFileKind::None,
            },
            input,
            roots,
            stem,
        ),
        "ymir" => resolve_simple(
            &SimpleSpec {
                engine_id: "ymir",
                saves_sub: "saves",
                states_sub: Some("state"),
                extensions: SATURN_SAVE_EXTS,
                default_ext: "bup",
                state_kind: StateFileKind::Ymir,
            },
            input,
            roots,
            stem,
        ),
        "ppsspp" => resolve_ppsspp(input, roots),
        "rpcs3" => resolve_rpcs3(input, roots),
        "dolphin" => resolve_dolphin(input, roots),
        "duckstation" => resolve_duckstation(input, roots),
        "pcsx2" => resolve_pcsx2(input, roots),
        "azahar" => resolve_azahar(input),
        "cemu" => resolve_cemu(),
        "vita3k" => resolve_vita3k(input, roots),
        other => unsupported(
            other,
            core,
            format!(
                "Automatic RomM save sync is not yet mapped for {other}; set a custom save folder in game settings"
            ),
        ),
    }
}

fn standalone_data_root(engine_id: &str, install: Option<&Installation>, roots: &Roots) -> PathBuf {
    if let Some(inst) = install {
        if inst.origin == Origin::Managed
            && let Some(manifest) = crate::engine(engine_id)
            && crate::portable::active_layout(&manifest, roots.os).is_some()
        {
            return roots.engine_home(engine_id);
        }
        if inst.origin == Origin::ExternalPortable
            && let Some(dir) = &inst.dir
        {
            return dir.clone();
        }
        if roots.os == Os::Windows
            && inst.origin == Origin::Managed
            && let Some(dir) = &inst.dir
        {
            return dir.clone();
        }
        if inst.origin == Origin::Flatpak
            && let Some(manifest) = crate::engine(engine_id)
            && let Some(flatpak_id) = manifest.flatpak_id()
        {
            return roots
                .home
                .join(".var/app")
                .join(flatpak_id)
                .join("data")
                .join(engine_id);
        }
    }
    match roots.os {
        Os::Linux => roots.home.join(".local/share").join(engine_id),
        Os::Macos => roots
            .home
            .join("Library/Application Support")
            .join(engine_id),
        Os::Windows => roots.home.join("AppData/Roaming").join(engine_id),
    }
}

fn resolve_simple(
    spec: &SimpleSpec,
    input: &ResolveSaveInput<'_>,
    roots: &Roots,
    stem: String,
) -> SaveTarget {
    let root = standalone_data_root(spec.engine_id, input.installation, roots);
    let candidate_save_dir = root.join(spec.saves_sub);
    let rom_dir = input.rom_path.parent().map(Path::to_path_buf);
    let save_dir = if candidate_save_dir.is_dir()
        || input
            .installation
            .is_some_and(|i| i.origin == Origin::Managed)
    {
        candidate_save_dir
    } else {
        rom_dir.unwrap_or(candidate_save_dir)
    };
    let states_dir = spec.states_sub.map(|sub| root.join(sub));

    let target = SaveTarget {
        engine_id: spec.engine_id.to_string(),
        core: None,
        emulator_tag: spec.engine_id.to_string(),
        kind: SaveTargetKind::SingleFile {
            save_dir: save_dir.clone(),
            stem: stem.clone(),
            extensions: spec.extensions.iter().map(|s| (*s).to_string()).collect(),
            default_ext: spec.default_ext.to_string(),
            states_dir,
            state_kind: spec.state_kind,
        },
        primary_path: None,
    };
    let primary_path = target
        .existing_single_save()
        .or_else(|| Some(save_dir.join(format!("{stem}.{}", spec.default_ext))));
    SaveTarget {
        primary_path,
        ..target
    }
}

fn resolve_ares(input: &ResolveSaveInput<'_>, roots: &Roots, stem: String) -> SaveTarget {
    let root = standalone_data_root("ares", input.installation, roots);
    let save_dir = root.join("Saves").join(input.system);
    let target = SaveTarget {
        engine_id: "ares".to_string(),
        core: None,
        emulator_tag: "ares".to_string(),
        kind: SaveTargetKind::SingleFile {
            save_dir: save_dir.clone(),
            stem: stem.clone(),
            extensions: ARES_SAVE_EXTS.iter().map(|s| (*s).to_string()).collect(),
            default_ext: "sav".to_string(),
            states_dir: None,
            state_kind: StateFileKind::None,
        },
        primary_path: None,
    };
    let primary_path = target
        .existing_single_save()
        .or_else(|| Some(save_dir.join(format!("{stem}.sav"))));
    SaveTarget {
        primary_path,
        ..target
    }
}

fn resolve_ppsspp(input: &ResolveSaveInput<'_>, roots: &Roots) -> SaveTarget {
    let Some(install) = input.installation else {
        return unsupported(
            "ppsspp",
            None,
            "PPSSPP installation could not be resolved".into(),
        );
    };
    let Some(serial) = detect_serial(Some(input.rom_path), Some("psp")) else {
        return unsupported(
            "ppsspp",
            None,
            "Could not detect PSP game serial for PPSSPP save directory".into(),
        );
    };
    let memstick = ppsspp_root(install, roots);
    let savedata_root = memstick.join("PSP").join("SAVEDATA");
    let states_dir = memstick.join("PSP").join("PPSSPP_STATE");
    let save_dir =
        find_serial_subdir(&savedata_root, &serial).unwrap_or_else(|| savedata_root.join(&serial));
    SaveTarget {
        engine_id: "ppsspp".to_string(),
        core: None,
        emulator_tag: "ppsspp".to_string(),
        kind: SaveTargetKind::GameDirectory {
            save_dir: save_dir.clone(),
            states_dir: Some(states_dir),
            state_kind: StateFileKind::Ppsspp,
            scoped: true,
        },
        primary_path: Some(save_dir),
    }
}

fn resolve_rpcs3(input: &ResolveSaveInput<'_>, roots: &Roots) -> SaveTarget {
    let Some(install) = input.installation else {
        return unsupported(
            "rpcs3",
            None,
            "RPCS3 installation could not be resolved".into(),
        );
    };
    let Some(serial) = detect_serial(Some(input.rom_path), Some("ps3")) else {
        return unsupported(
            "rpcs3",
            None,
            "Could not detect PS3 game serial for RPCS3 savedata".into(),
        );
    };
    let root = rpcs3_root(install, roots);
    let savedata_root = root.join("dev_hdd0/home/00000001/savedata");
    let save_dir =
        find_serial_subdir(&savedata_root, &serial).unwrap_or_else(|| savedata_root.join(&serial));
    SaveTarget {
        engine_id: "rpcs3".to_string(),
        core: None,
        emulator_tag: "rpcs3".to_string(),
        kind: SaveTargetKind::GameDirectory {
            save_dir: save_dir.clone(),
            states_dir: None,
            state_kind: StateFileKind::None,
            scoped: true,
        },
        primary_path: Some(save_dir),
    }
}

fn resolve_dolphin(input: &ResolveSaveInput<'_>, roots: &Roots) -> SaveTarget {
    let Some(install) = input.installation else {
        return unsupported(
            "dolphin",
            None,
            "Dolphin installation could not be resolved".into(),
        );
    };
    let user_root = dolphin_user_root(install, roots);
    let serial = detect_serial(Some(input.rom_path), Some(input.system));

    if input.system.eq_ignore_ascii_case("wii") {
        let Some(game_id) = serial else {
            return unsupported(
                "dolphin",
                None,
                "Could not detect Wii GameID for Dolphin NAND save folder".into(),
            );
        };
        let title_hex: String = game_id
            .as_bytes()
            .iter()
            .take(4)
            .map(|b| format!("{b:02x}"))
            .collect();
        let save_dir = user_root
            .join("Wii/title/00010000")
            .join(title_hex)
            .join("data");
        return SaveTarget {
            engine_id: "dolphin".to_string(),
            core: None,
            emulator_tag: "dolphin".to_string(),
            kind: SaveTargetKind::GameDirectory {
                save_dir: save_dir.clone(),
                states_dir: None,
                state_kind: StateFileKind::None,
                scoped: true,
            },
            primary_path: Some(save_dir),
        };
    }

    let ini_path = dolphin_config(install, roots).join("Dolphin.ini");
    let ini = std::fs::read_to_string(&ini_path).unwrap_or_default();
    let slot_a = ini_value(&ini, "Core", "SlotA").unwrap_or_else(|| "8".to_string());
    let region = dolphin_gc_region(serial.as_deref());

    if slot_a.trim() == "8"
        && let Some(game_id) = serial
    {
        let gci_dir = user_root.join("GC").join(region).join("Card A");
        let per_game_dir = gci_dir.join(&game_id);
        if per_game_dir.is_dir() {
            return SaveTarget {
                engine_id: "dolphin".to_string(),
                core: None,
                emulator_tag: "dolphin".to_string(),
                kind: SaveTargetKind::GameDirectory {
                    save_dir: per_game_dir.clone(),
                    states_dir: None,
                    state_kind: StateFileKind::None,
                    scoped: true,
                },
                primary_path: Some(per_game_dir),
            };
        }
        return SaveTarget {
            engine_id: "dolphin".to_string(),
            core: None,
            emulator_tag: "dolphin".to_string(),
            kind: SaveTargetKind::SharedContainer {
                container_path: gci_dir,
                reason: "Dolphin's GameCube GCI Folder stores .gci files for multiple games in one directory. Per-game GCI filtering is not yet supported in v1 so other GameCube saves are never overwritten.".into(),
            },
            primary_path: None,
        };
    }

    let container_path = user_root
        .join("GC")
        .join(format!("MemoryCardA.{region}.raw"));
    SaveTarget {
        engine_id: "dolphin".to_string(),
        core: None,
        emulator_tag: "dolphin".to_string(),
        kind: SaveTargetKind::SharedContainer {
            container_path,
            reason: "Dolphin is configured to use a shared GameCube memory card (.raw). Switch Slot A to GCI Folder to enable RomM save sync.".into(),
        },
        primary_path: None,
    }
}

fn dolphin_gc_region(serial: Option<&str>) -> &'static str {
    match serial.and_then(|s| s.as_bytes().get(3).copied()) {
        Some(b'P' | b'D' | b'F' | b'I' | b'S' | b'X' | b'Y') => "EUR",
        Some(b'J') => "JAP",
        _ => "USA",
    }
}

fn resolve_duckstation(input: &ResolveSaveInput<'_>, roots: &Roots) -> SaveTarget {
    let Some(install) = input.installation else {
        return unsupported(
            "duckstation",
            None,
            "DuckStation installation could not be resolved".into(),
        );
    };
    let root = duckstation_root(install, roots);
    let ini = std::fs::read_to_string(root.join("settings.ini")).unwrap_or_default();
    let card_type =
        ini_value(&ini, "MemoryCards", "Card1Type").unwrap_or_else(|| "PerGameTitle".to_string());
    let memcards = root.join("memcards");

    if card_type.eq_ignore_ascii_case("Shared") {
        return SaveTarget {
            engine_id: "duckstation".to_string(),
            core: None,
            emulator_tag: "duckstation".to_string(),
            kind: SaveTargetKind::SharedContainer {
                container_path: memcards.join("shared_card_1.mcd"),
                reason: "DuckStation is configured to use a shared memory card. Switch Memory Card 1 to Per-Game to enable RomM save sync.".into(),
            },
            primary_path: None,
        };
    }

    let serial = detect_serial(Some(input.rom_path), Some("psx"));
    let stem = serial
        .map(|s| format!("{s}_1"))
        .unwrap_or_else(|| format!("{}_1", effective_stem(input.rom_path, input.rom_stem)));
    let target = SaveTarget {
        engine_id: "duckstation".to_string(),
        core: None,
        emulator_tag: "duckstation".to_string(),
        kind: SaveTargetKind::SingleFile {
            save_dir: memcards.clone(),
            stem: stem.clone(),
            extensions: vec!["mcd".to_string(), "mcr".to_string(), "srm".to_string()],
            default_ext: "mcd".to_string(),
            states_dir: None,
            state_kind: StateFileKind::None,
        },
        primary_path: None,
    };
    let primary_path = target
        .existing_single_save()
        .or_else(|| Some(memcards.join(format!("{stem}.mcd"))));
    SaveTarget {
        primary_path,
        ..target
    }
}

fn resolve_pcsx2(input: &ResolveSaveInput<'_>, roots: &Roots) -> SaveTarget {
    let Some(install) = input.installation else {
        return unsupported(
            "pcsx2",
            None,
            "PCSX2 installation could not be resolved".into(),
        );
    };
    let root = pcsx2_root(install, roots);
    let ini = std::fs::read_to_string(root.join("inis/PCSX2.ini")).unwrap_or_default();
    let slot1 = ini_value(&ini, "MemoryCards", "Slot1_Filename")
        .unwrap_or_else(|| "Mcd001.ps2".to_string());
    let memcards = root.join("memcards");
    let card_path = memcards.join(slot1.trim());

    if card_path.is_dir()
        && let Some(serial) = detect_serial(Some(input.rom_path), Some("ps2"))
    {
        let save_dir =
            find_serial_subdir(&card_path, &serial).unwrap_or_else(|| card_path.join(&serial));
        return SaveTarget {
            engine_id: "pcsx2".to_string(),
            core: None,
            emulator_tag: "pcsx2".to_string(),
            kind: SaveTargetKind::GameDirectory {
                save_dir: save_dir.clone(),
                states_dir: None,
                state_kind: StateFileKind::None,
                scoped: true,
            },
            primary_path: Some(save_dir),
        };
    }

    SaveTarget {
        engine_id: "pcsx2".to_string(),
        core: None,
        emulator_tag: "pcsx2".to_string(),
        kind: SaveTargetKind::SharedContainer {
            container_path: card_path,
            reason: "PCSX2 is configured to use a shared .ps2 memory card image. Switch Slot 1 to a Folder memory card to enable RomM save sync.".into(),
        },
        primary_path: None,
    }
}

fn resolve_azahar(input: &ResolveSaveInput<'_>) -> SaveTarget {
    if input.installation.is_none() {
        return unsupported(
            "azahar",
            None,
            "Azahar installation could not be resolved".into(),
        );
    }
    unsupported(
        "azahar",
        None,
        "Azahar 3DS save paths depend on the 64-bit title ID; set a custom save folder in game settings to enable RomM save sync".into(),
    )
}

fn resolve_cemu() -> SaveTarget {
    unsupported(
        "cemu",
        None,
        "Cemu Wii U save paths depend on the 64-bit title ID; set a custom save folder in game settings to enable RomM save sync".into(),
    )
}

fn resolve_vita3k(input: &ResolveSaveInput<'_>, roots: &Roots) -> SaveTarget {
    let root = standalone_data_root("vita3k", input.installation, roots);
    let Some(serial) = detect_serial(Some(input.rom_path), Some("psvita")) else {
        return unsupported(
            "vita3k",
            None,
            "Could not detect PS Vita title ID for Vita3K savedata; set a custom save folder in game settings".into(),
        );
    };
    let title_id = serial.replace('-', "");
    let save_dir = root.join("ux0/user/00/savedata").join(title_id);
    SaveTarget {
        engine_id: "vita3k".to_string(),
        core: None,
        emulator_tag: "vita3k".to_string(),
        kind: SaveTargetKind::GameDirectory {
            save_dir: save_dir.clone(),
            states_dir: None,
            state_kind: StateFileKind::None,
            scoped: true,
        },
        primary_path: Some(save_dir),
    }
}

fn find_serial_subdir(root: &Path, serial: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(root).ok()?;
    let target = serial.to_ascii_uppercase();
    let mut matches: Vec<PathBuf> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_dir() {
                return None;
            }
            let name = path.file_name()?.to_str()?.to_ascii_uppercase();
            name.contains(&target).then_some(path)
        })
        .collect();
    matches.sort();
    matches.into_iter().next()
}

fn ini_value(text: &str, section: &str, key: &str) -> Option<String> {
    let header = format!("[{section}]");
    let mut in_section = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed.eq_ignore_ascii_case(&header);
            continue;
        }
        if !in_section || trimmed.is_empty() || trimmed.starts_with(['#', ';']) {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case(key)
        {
            return Some(v.trim().to_string());
        }
    }
    None
}
