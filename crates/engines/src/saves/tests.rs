use std::path::Path;

use crate::cheevos::{Roots, dolphin_config, duckstation_root, pcsx2_root, ppsspp_root};
use crate::discovery::{Installation, Origin};
use crate::host::Os;

use super::{ResolveSaveInput, SaveTargetKind, resolve};

fn test_roots(base: &Path) -> Roots {
    Roots {
        os: Os::Linux,
        home: base.join("home"),
        xdg_config: base.join("config"),
        documents: base.join("docs"),
        retroarch_home: base.join("ra-home"),
        engine_homes: base.join("engine-homes"),
    }
}

fn managed_install(base: &Path, id: &str) -> Installation {
    Installation {
        engine: id.into(),
        origin: Origin::Managed,
        program: base.join("engines").join(id).join("bin"),
        dir: Some(base.join("engines").join(id)),
        version: Some("1.0".into()),
        flatpak: None,
        size: 0,
    }
}

#[test]
fn retroarch_resolves_managed_and_sorted_save_and_state_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let roots = test_roots(dir.path());
    std::fs::create_dir_all(&roots.retroarch_home).unwrap();
    std::fs::write(
        roots.retroarch_home.join("retroarch.cfg"),
        format!(
            "savefile_directory = \"{}\"\nsavestate_directory = \"{}\"\nsort_savefiles_enable = \"true\"\nsort_savestates_enable = \"true\"\n",
            roots.retroarch_home.join("saves").display(),
            roots.retroarch_home.join("states").display(),
        ),
    )
    .unwrap();

    let rom_dir = dir.path().join("roms/snes");
    let rom = rom_dir.join("Super Metroid (USA).sfc");
    let install = managed_install(dir.path(), "retroarch");
    let target = resolve(
        &ResolveSaveInput {
            engine_id: "retroarch",
            core: Some("snes9x"),
            system: "snes",
            rom_path: &rom,
            rom_stem: "Super Metroid (USA)",
            installation: Some(&install),
            own_settings: false,
            override_path: None,
        },
        &roots,
    );

    assert!(target.is_supported());
    assert_eq!(target.emulator_tag, "retroarch");
    assert_eq!(target.core.as_deref(), Some("snes9x"));
    assert_eq!(
        target.primary_path.as_deref(),
        Some(
            roots
                .retroarch_home
                .join("saves/snes9x/Super Metroid (USA).srm")
                .as_path()
        )
    );

    assert!(target.is_state_compatible(Some("retroarch"), Some("snes9x")));
    assert!(!target.is_state_compatible(Some("retroarch"), Some("bsnes")));
    assert!(!target.is_state_compatible(Some("mgba"), Some("snes9x")));
    assert!(!target.is_state_compatible(Some("retroarch"), None));

    let dest = target
        .destination_single_save(Some("../../evil.sav"))
        .unwrap();
    assert_eq!(
        dest,
        roots
            .retroarch_home
            .join("saves/snes9x/Super Metroid (USA).sav")
    );

    let states_dir = roots.retroarch_home.join("states/snes9x");
    std::fs::create_dir_all(&states_dir).unwrap();
    std::fs::write(states_dir.join("Super Metroid (USA).state"), b"s0").unwrap();
    std::fs::write(states_dir.join("Super Metroid (USA).state1"), b"s1").unwrap();
    std::fs::write(states_dir.join("Super Metroid (USA).state.auto"), b"sa").unwrap();
    std::fs::write(states_dir.join("Other Game.state1"), b"other").unwrap();
    let found = target.discover_state_files();
    assert_eq!(found.len(), 3);
}

#[test]
fn shared_memory_cards_are_detected_and_refused_for_dolphin_duckstation_and_pcsx2() {
    let dir = tempfile::tempdir().unwrap();
    let roots = test_roots(dir.path());

    let dolphin_inst = managed_install(dir.path(), "dolphin");
    let dolphin_cfg = dolphin_config(&dolphin_inst, &roots);
    std::fs::create_dir_all(&dolphin_cfg).unwrap();
    std::fs::write(dolphin_cfg.join("Dolphin.ini"), "[Core]\nSlotA = 1\n").unwrap();
    let gc_rom = dir.path().join("GALE01.iso");
    let dolphin_target = resolve(
        &ResolveSaveInput {
            engine_id: "dolphin",
            core: None,
            system: "gamecube",
            rom_path: &gc_rom,
            rom_stem: "GALE01",
            installation: Some(&dolphin_inst),
            own_settings: false,
            override_path: None,
        },
        &roots,
    );
    assert!(matches!(
        dolphin_target.kind,
        SaveTargetKind::SharedContainer { .. }
    ));
    assert!(!dolphin_target.is_supported());

    let ds_inst = managed_install(dir.path(), "duckstation");
    let ds_root = duckstation_root(&ds_inst, &roots);
    std::fs::create_dir_all(&ds_root).unwrap();
    std::fs::write(
        ds_root.join("settings.ini"),
        "[MemoryCards]\nCard1Type = Shared\n",
    )
    .unwrap();
    let psx_rom = dir.path().join("SLUS-00707.chd");
    let ds_shared = resolve(
        &ResolveSaveInput {
            engine_id: "duckstation",
            core: None,
            system: "psx",
            rom_path: &psx_rom,
            rom_stem: "SLUS-00707",
            installation: Some(&ds_inst),
            own_settings: false,
            override_path: None,
        },
        &roots,
    );
    assert!(matches!(
        ds_shared.kind,
        SaveTargetKind::SharedContainer { .. }
    ));

    std::fs::write(
        ds_root.join("settings.ini"),
        "[MemoryCards]\nCard1Type = PerGameTitle\n",
    )
    .unwrap();
    let ds_per_game = resolve(
        &ResolveSaveInput {
            engine_id: "duckstation",
            core: None,
            system: "psx",
            rom_path: &psx_rom,
            rom_stem: "SLUS-00707",
            installation: Some(&ds_inst),
            own_settings: false,
            override_path: None,
        },
        &roots,
    );
    assert!(matches!(
        ds_per_game.kind,
        SaveTargetKind::SingleFile { .. }
    ));
    assert!(ds_per_game.is_supported());

    let pcsx2_inst = managed_install(dir.path(), "pcsx2");
    let p2_root = pcsx2_root(&pcsx2_inst, &roots);
    std::fs::create_dir_all(p2_root.join("inis")).unwrap();
    std::fs::write(
        p2_root.join("inis/PCSX2.ini"),
        "[MemoryCards]\nSlot1_Filename = Mcd001.ps2\n",
    )
    .unwrap();
    let ps2_rom = dir.path().join("SLUS-20312.chd");
    let p2_shared = resolve(
        &ResolveSaveInput {
            engine_id: "pcsx2",
            core: None,
            system: "ps2",
            rom_path: &ps2_rom,
            rom_stem: "SLUS-20312",
            installation: Some(&pcsx2_inst),
            own_settings: false,
            override_path: None,
        },
        &roots,
    );
    assert!(matches!(
        p2_shared.kind,
        SaveTargetKind::SharedContainer { .. }
    ));

    std::fs::create_dir_all(p2_root.join("memcards/FolderCard.ps2/BASLUS-20312")).unwrap();
    std::fs::write(
        p2_root.join("inis/PCSX2.ini"),
        "[MemoryCards]\nSlot1_Filename = FolderCard.ps2\n",
    )
    .unwrap();
    let p2_folder = resolve(
        &ResolveSaveInput {
            engine_id: "pcsx2",
            core: None,
            system: "ps2",
            rom_path: &ps2_rom,
            rom_stem: "SLUS-20312",
            installation: Some(&pcsx2_inst),
            own_settings: false,
            override_path: None,
        },
        &roots,
    );
    assert!(matches!(
        p2_folder.kind,
        SaveTargetKind::GameDirectory { scoped: true, .. }
    ));
}

#[test]
fn ppsspp_and_override_paths_resolve_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let roots = test_roots(dir.path());
    let psp_inst = managed_install(dir.path(), "ppsspp");
    let memstick = ppsspp_root(&psp_inst, &roots);
    let save_sub = memstick.join("PSP/SAVEDATA/ULUS10566DATA00");
    std::fs::create_dir_all(&save_sub).unwrap();

    let psp_rom = dir.path().join("ULUS-10566.iso");
    let target = resolve(
        &ResolveSaveInput {
            engine_id: "ppsspp",
            core: None,
            system: "psp",
            rom_path: &psp_rom,
            rom_stem: "ULUS-10566",
            installation: Some(&psp_inst),
            own_settings: false,
            override_path: None,
        },
        &roots,
    );
    assert_eq!(target.primary_path.as_deref(), Some(save_sub.as_path()));
    assert!(matches!(
        target.kind,
        SaveTargetKind::GameDirectory { scoped: true, .. }
    ));

    let custom_dir = dir.path().join("custom-dir");
    std::fs::create_dir_all(&custom_dir).unwrap();
    let ov_dir = resolve(
        &ResolveSaveInput {
            engine_id: "cemu",
            core: None,
            system: "wiiu",
            rom_path: &psp_rom,
            rom_stem: "my_game",
            installation: None,
            own_settings: false,
            override_path: Some(&custom_dir),
        },
        &roots,
    );
    assert!(matches!(
        ov_dir.kind,
        SaveTargetKind::GameDirectory { scoped: false, .. }
    ));

    let custom_file = dir.path().join("custom/my_game.sav");
    let ov = resolve(
        &ResolveSaveInput {
            engine_id: "cemu",
            core: None,
            system: "wiiu",
            rom_path: &psp_rom,
            rom_stem: "my_game",
            installation: None,
            own_settings: false,
            override_path: Some(&custom_file),
        },
        &roots,
    );
    assert!(matches!(ov.kind, SaveTargetKind::SingleFile { .. }));
    assert_eq!(ov.primary_path.as_deref(), Some(custom_file.as_path()));
    assert_eq!(
        ov.destination_single_save(Some("cloud.srm")).as_deref(),
        Some(custom_file.as_path())
    );

    // Explicit file overrides outside RETROARCH_SAVE_EXTS (`.bup`, existing `.dat`,
    // and existing extensionless files) must keep their exact filename on both
    // upload discovery and download destination.
    let custom_bup = dir.path().join("custom/nights.bup");
    std::fs::create_dir_all(custom_bup.parent().unwrap()).unwrap();
    std::fs::write(&custom_bup, b"saturn-save").unwrap();
    let ov_bup = resolve(
        &ResolveSaveInput {
            engine_id: "ymir",
            core: None,
            system: "saturn",
            rom_path: &psp_rom,
            rom_stem: "nights",
            installation: None,
            own_settings: false,
            override_path: Some(&custom_bup),
        },
        &roots,
    );
    assert_eq!(
        ov_bup.existing_single_save().as_deref(),
        Some(custom_bup.as_path())
    );
    assert_eq!(
        ov_bup
            .destination_single_save(Some("remote.srm"))
            .as_deref(),
        Some(custom_bup.as_path())
    );

    let custom_dat = dir.path().join("custom/profile.dat");
    std::fs::write(&custom_dat, b"raw-dat").unwrap();
    let ov_dat = resolve(
        &ResolveSaveInput {
            engine_id: "cemu",
            core: None,
            system: "wiiu",
            rom_path: &psp_rom,
            rom_stem: "profile",
            installation: None,
            own_settings: false,
            override_path: Some(&custom_dat),
        },
        &roots,
    );
    assert_eq!(
        ov_dat.existing_single_save().as_deref(),
        Some(custom_dat.as_path())
    );
    assert_eq!(
        ov_dat
            .destination_single_save(Some("remote.srm"))
            .as_deref(),
        Some(custom_dat.as_path())
    );

    // Dolphin GC flat GCI Folder (`SlotA = 8`, shared `GC/USA/Card A`) must be
    // classified as SharedContainer so sibling GC games are never packed or overwritten.
    let dolphin_inst = managed_install(dir.path(), "dolphin");
    let dolphin_cfg = crate::cheevos::dolphin_config(&dolphin_inst, &roots);
    let dolphin_user = crate::cheevos::dolphin_user_root(&dolphin_inst, &roots);
    std::fs::create_dir_all(&dolphin_cfg).unwrap();
    std::fs::create_dir_all(dolphin_user.join("GC/USA/Card A")).unwrap();
    std::fs::write(dolphin_cfg.join("Dolphin.ini"), "[Core]\nSlotA = 8\n").unwrap();
    std::fs::write(
        dolphin_user.join("GC/USA/Card A/01-GALE-Melee.gci"),
        b"melee",
    )
    .unwrap();
    std::fs::write(dolphin_user.join("GC/USA/Card A/01-GM4E-Kart.gci"), b"kart").unwrap();
    let gc_rom = dir.path().join("GALE01.iso");
    let gc_flat = resolve(
        &ResolveSaveInput {
            engine_id: "dolphin",
            core: None,
            system: "gc",
            rom_path: &gc_rom,
            rom_stem: "GALE01",
            installation: Some(&dolphin_inst),
            own_settings: false,
            override_path: None,
        },
        &roots,
    );
    assert!(matches!(
        gc_flat.kind,
        SaveTargetKind::SharedContainer { .. }
    ));
    assert!(!gc_flat.is_supported());
}
