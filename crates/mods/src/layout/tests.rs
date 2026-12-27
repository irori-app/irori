use super::*;

fn touch(root: &Path, rel: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"x").unwrap();
}

fn unreal_game(root: &Path) -> PathBuf {
    let game = root.join("game");
    touch(&game, "Engine/Binaries/x.dll");
    touch(&game, "Pal/Content/Paks/Pal-Windows.pak");
    touch(&game, "Pal/Binaries/Win64/Pal.exe");
    touch(&game, "Palworld.exe");
    game
}

/// Where an archive unpacked into `name` under `root` goes.
fn place(root: &Path, game: &Path, name: &str, files: &[&str]) -> String {
    let unpacked = root.join(name);
    for f in files {
        touch(&unpacked, f);
    }
    let content = content_root(&unpacked, game);
    target_prefix(&content, game)
}

#[test]
fn unreal_packages_go_to_the_mods_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let game = unreal_game(tmp.path());
    assert_eq!(unreal_project(&game).as_deref(), Some("Pal"));
    let p = |name: &str, files: &[&str]| place(tmp.path(), &game, name, files);
    assert_eq!(
        p(
            "a",
            &[
                "MyMod/MyMod_P.pak",
                "MyMod/MyMod_P.ucas",
                "MyMod/MyMod_P.utoc"
            ]
        ),
        "Pal/Content/Paks/~mods"
    );
    assert_eq!(p("b", &["~mods/x.pak"]), "Pal/Content/Paks");
    assert_eq!(
        p("c", &["LogicMods/x.pak", "~mods/y.pak"]),
        "Pal/Content/Paks"
    );
    assert_eq!(p("d", &["Paks/LogicMods/x.pak"]), "Pal/Content");
    assert_eq!(
        p(
            "e",
            &[
                "Wrapper/Binaries/Win64/dwmapi.dll",
                "Wrapper/Binaries/Win64/ue4ss/UE4SS.dll"
            ]
        ),
        "Pal"
    );
    // Mirroring the game folder already.
    assert_eq!(p("f", &["Pal/Content/Paks/~mods/x.pak", "readme.txt"]), "");
}

#[test]
fn folders_one_level_down_are_found() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("game");
    touch(&game, "Game/Mods/readme.txt");
    touch(&game, "Game.exe");
    let p = |name: &str, files: &[&str]| place(tmp.path(), &game, name, files);
    assert_eq!(p("a", &["Mods/Cool/mod.lua", "notes.txt"]), "Game");
    assert_eq!(p("b", &["NewFolder/x.txt", "y.txt"]), "");
    // Two folders could take it: left at the root.
    touch(&game, "Other/Mods/readme.txt");
    assert_eq!(p("c", &["Mods/Cool/mod.lua", "notes.txt"]), "");
    assert!(unreal_project(&game).is_none());
}

#[test]
fn psarc_mods_go_to_cache_pc_psarc() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("tsushima");
    touch(&game, "GhostOfTsushima.exe");
    touch(&game, "cache_pc/psarc/base.psarc");
    assert_eq!(psarc_dir(&game).as_deref(), Some("cache_pc/psarc"));
    let p = |name: &str, files: &[&str]| place(tmp.path(), &game, name, files);

    // Loose .psarc at archive root (issue #621).
    assert_eq!(
        p("loose", &["gapack_bitmaps_z_Colorful_maps_Water_Fog.psarc"]),
        "cache_pc/psarc"
    );
    // Wrapped in a mod folder, with multiple archives and sidecar docs.
    assert_eq!(
        p(
            "wrapped",
            &[
                "Colorful Maps/a.psarc",
                "Colorful Maps/b.psarc",
                "Colorful Maps/README.txt",
                "Colorful Maps/changelog.md",
                "Colorful Maps/LICENSE",
            ]
        ),
        "cache_pc/psarc"
    );
    // Already mirrored from the game root (bare or wrapped).
    assert_eq!(p("mirrored", &["cache_pc/psarc/mod.psarc"]), "");
    assert_eq!(
        p("wrapped_mirrored", &["Wrapper/cache_pc/psarc/mod.psarc"]),
        ""
    );
    // Partial `psarc/` folder: placed under `cache_pc` by marker_prefix
    // whether alone or paired with a readme, landing in `cache_pc/psarc/`.
    assert_eq!(p("psarc_dir_only", &["psarc/mod.psarc"]), "cache_pc");
    assert_eq!(
        p("psarc_dir_with_doc", &["psarc/mod.psarc", "readme.txt"]),
        "cache_pc"
    );
    // Non-.psarc or mixed root files stay at the game root.
    assert_eq!(p("dll_only", &["dinput8.dll"]), "");
    assert_eq!(p("mixed", &["mod.psarc", "dinput8.dll"]), "");

    // Games without cache_pc/psarc leave loose .psarc files at the root.
    let plain = tmp.path().join("plain");
    touch(&plain, "Game.exe");
    assert!(psarc_dir(&plain).is_none());
    assert_eq!(place(tmp.path(), &plain, "plain_psarc", &["a.psarc"]), "");

    // Preserves the game folder's casing and imports to the aligned path.
    let cased = tmp.path().join("cased");
    touch(&cased, "Cache_PC/PSARC/base.psarc");
    let unpacked = tmp.path().join("cased_mod");
    touch(&unpacked, "MOD.PSARC");
    touch(&unpacked, "ReadMe.MD");
    let root = content_root(&unpacked, &cased);
    let prefix = target_prefix(&root, &cased);
    assert_eq!(prefix, "Cache_PC/PSARC");
    let tree = tmp.path().join("cased_tree");
    let moved = import(&root, &tree, &cased, |rel| Some(prefixed(&prefix, rel))).unwrap();
    assert_eq!(moved, 2);
    assert!(tree.join("Cache_PC/PSARC/MOD.PSARC").is_file());
    assert!(tree.join("Cache_PC/PSARC/ReadMe.MD").is_file());
}

#[test]
fn sfse_and_f4sevr_plugin_archives_land_in_data() {
    let tmp = tempfile::tempdir().unwrap();
    let starfield = tmp.path().join("starfield");
    touch(&starfield, "Starfield.exe");
    touch(&starfield, "Data/Starfield.esm");
    let p = |name: &str, files: &[&str]| place(tmp.path(), &starfield, name, files);

    // Address Library & Engine Fixes ship SFSE/Plugins/... without a Data wrapper (issue #735).
    let addr_unpacked = tmp.path().join("addr_lib");
    touch(&addr_unpacked, "SFSE/Plugins/versionlib-1-16-244-0.bin");
    touch(&addr_unpacked, "SFSE/Plugins/versionlib-1-16-242-0.bin");
    let addr_root = content_root(&addr_unpacked, &starfield);
    assert_eq!(addr_root, addr_unpacked);
    let addr_prefix = target_prefix(&addr_root, &starfield);
    assert_eq!(addr_prefix, "Data");
    let addr_tree = tmp.path().join("addr_tree");
    let moved = import(&addr_root, &addr_tree, &starfield, |rel| {
        Some(prefixed(&addr_prefix, rel))
    })
    .unwrap();
    assert_eq!(moved, 2);
    assert!(
        addr_tree
            .join("Data/SFSE/Plugins/versionlib-1-16-244-0.bin")
            .is_file()
    );
    assert!(
        addr_tree
            .join("Data/SFSE/Plugins/versionlib-1-16-242-0.bin")
            .is_file()
    );

    assert_eq!(
        p(
            "engine_fixes",
            &[
                "SFSE/Plugins/StarfieldEngineFixes.dll",
                "SFSE/Plugins/StarfieldEngineFixes.ini",
            ]
        ),
        "Data"
    );
    // Wrapped in a mod folder: unwrap only the wrapper, preserve SFSE/Plugins.
    let wrapped = tmp.path().join("wrapped_sfse");
    touch(
        &wrapped,
        "EngineFixes/SFSE/Plugins/StarfieldEngineFixes.dll",
    );
    let wrapped_root = content_root(&wrapped, &starfield);
    assert!(wrapped_root.ends_with("EngineFixes"));
    assert_eq!(target_prefix(&wrapped_root, &starfield), "Data");

    // Sidecar readme next to SFSE/ still targets Data.
    assert_eq!(
        p("with_readme", &["SFSE/Plugins/mod.dll", "README.txt"]),
        "Data"
    );
    // Already mirrored from game root (e.g. Baka Achievement Enabler) stays at root.
    assert_eq!(
        p(
            "mirrored_sfse",
            &["Data/SFSE/plugins/BakaAchievementEnabler.dll"]
        ),
        ""
    );
    // SFSE itself (loader + runtime DLL) stays at the game root.
    assert_eq!(
        p(
            "sfse_itself",
            &[
                "sfse_0_2_21/sfse_loader.exe",
                "sfse_0_2_21/sfse_1_16_244.dll",
                "sfse_0_2_21/sfse_readme.txt",
            ]
        ),
        ""
    );

    // Fallout 4 VR script extender folder also targets Data.
    let fo4vr = tmp.path().join("fo4vr");
    touch(&fo4vr, "Fallout4VR.exe");
    touch(&fo4vr, "Data/Fallout4.esm");
    assert_eq!(
        place(
            tmp.path(),
            &fo4vr,
            "f4sevr_plugin",
            &["F4SEVR/Plugins/fix.dll"]
        ),
        "Data"
    );
}

#[test]
fn every_bethesda_script_extender_is_in_data_folders() {
    use crate::bethesda::Game;

    let all = [
        Game::Oblivion,
        Game::Fallout3,
        Game::FalloutNv,
        Game::Skyrim,
        Game::SkyrimSe,
        Game::SkyrimVr,
        Game::Fallout4,
        Game::Fallout4Vr,
        Game::Starfield,
    ];
    for game in all {
        match game {
            Game::Oblivion
            | Game::Fallout3
            | Game::FalloutNv
            | Game::Skyrim
            | Game::SkyrimSe
            | Game::SkyrimVr
            | Game::Fallout4
            | Game::Fallout4Vr
            | Game::Starfield => {}
        }
        let extender = game.extender_name().to_ascii_lowercase();
        assert!(
            DATA_FOLDERS.contains(&extender.as_str()),
            "DATA_FOLDERS is missing `{extender}` for {game:?}"
        );
    }
}

/// Import `files` into a temporary tree using `content_root_with_mods` and
/// `target_prefix_with_mods`, returning the sorted resulting relative paths.
fn import_paths(
    root: &Path,
    game: &Path,
    name: &str,
    files: &[&str],
    mod_files: &[&str],
) -> Vec<String> {
    let unpacked = root.join(format!("unpacked_{name}"));
    for f in files {
        touch(&unpacked, f);
    }
    let existing: Vec<String> = mod_files.iter().map(|s| (*s).to_string()).collect();
    let content = content_root_with_mods(&unpacked, game, &existing);
    let prefix = target_prefix_with_mods(&content, game, &existing);
    let tree = root.join(format!("tree_{name}"));
    import(&content, &tree, game, |rel| Some(prefixed(&prefix, rel))).unwrap();
    walk_files(&tree)
        .unwrap()
        .into_iter()
        .map(|(rel, _)| rel)
        .collect()
}

#[test]
fn nested_single_dll_and_loader_archives_preserve_directory_structure() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("silksong");
    touch(&game, "Hollow Knight Silksong.exe");
    touch(&game, "Hollow Knight Silksong_Data/level0");
    touch(&game, "README.txt");

    let bepinex_core = &[
        "BepInEx/core/BepInEx.dll",
        "winhttp.dll",
        "doorstop_config.ini",
    ];
    let bepinex_with_plugin = &[
        "BepInEx/core/BepInEx.dll",
        "BepInEx/plugins/OtherMod.dll",
        "winhttp.dll",
    ];

    // Issue #744: single DLL inside `BepInEx/plugins/` must not be flattened,
    // whether BepInEx is already installed as a managed mod or not yet installed.
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "single_dll_with_loader",
            &["BepInEx/plugins/AlwaysCompass.dll"],
            bepinex_core,
        ),
        ["BepInEx/plugins/AlwaysCompass.dll"]
    );
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "single_dll_without_loader",
            &["BepInEx/plugins/AlwaysCompass.dll"],
            &[],
        ),
        ["BepInEx/plugins/AlwaysCompass.dll"]
    );

    // Multiple files under a single nested directory chain also preserve hierarchy.
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "multi_in_plugins",
            &[
                "BepInEx/plugins/AlwaysCompass.dll",
                "BepInEx/plugins/AlwaysCompass.cfg",
                "BepInEx/plugins/README.txt",
            ],
            bepinex_core,
        ),
        [
            "BepInEx/plugins/AlwaysCompass.cfg",
            "BepInEx/plugins/AlwaysCompass.dll",
            "BepInEx/plugins/README.txt",
        ]
    );

    // A version wrapper around `BepInEx/` is unwrapped, keeping `BepInEx/plugins/`.
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "wrapped_bepinex_without_loader",
            &["AlwaysCompass-1.0/BepInEx/plugins/AlwaysCompass.dll"],
            &[],
        ),
        ["BepInEx/plugins/AlwaysCompass.dll"]
    );
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "wrapped_bepinex_with_loader",
            &["AlwaysCompass-1.0/BepInEx/plugins/AlwaysCompass.dll"],
            bepinex_core,
        ),
        ["BepInEx/plugins/AlwaysCompass.dll"]
    );

    // Partial `plugins/` archive lands inside `BepInEx/` via marker_prefix
    // when an enabled mod already establishes `BepInEx/plugins/`.
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "partial_plugins",
            &["plugins/AlwaysCompass.dll"],
            bepinex_with_plugin,
        ),
        ["BepInEx/plugins/AlwaysCompass.dll"]
    );
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "wrapped_partial_plugins",
            &["AlwaysCompass-1.0/plugins/AlwaysCompass.dll"],
            bepinex_with_plugin,
        ),
        ["BepInEx/plugins/AlwaysCompass.dll"]
    );

    // Unknown loader/framework hierarchies are never flattened, even with a nested .exe.
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "unknown_loader_dll",
            &["CustomLoader/plugins/SomeMod.dll"],
            &[],
        ),
        ["CustomLoader/plugins/SomeMod.dll"]
    );
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "unknown_loader_nested_exe",
            &["CustomLoader/bin/helper.exe"],
            &[],
        ),
        ["CustomLoader/bin/helper.exe"]
    );
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "mods_subfolder_tree",
            &["Mods/MyMod/manifest.json", "Mods/MyMod/MyMod.dll"],
            &[],
        ),
        ["Mods/MyMod/MyMod.dll", "Mods/MyMod/manifest.json"]
    );

    // Single-wrapper loader/proxy releases still unwrap cleanly to the game root.
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "wrapped_bepinex_release",
            &[
                "BepInEx_win_x64_5.4.23/BepInEx/core/BepInEx.dll",
                "BepInEx_win_x64_5.4.23/winhttp.dll",
                "BepInEx_win_x64_5.4.23/doorstop_config.ini",
            ],
            &[],
        ),
        [
            "BepInEx/core/BepInEx.dll",
            "doorstop_config.ini",
            "winhttp.dll",
        ]
    );
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "wrapped_proxy_dll",
            &["OptiScaler_v0.7/dxgi.dll", "OptiScaler_v0.7/OptiScaler.ini"],
            &[],
        ),
        ["OptiScaler.ini", "dxgi.dll"]
    );

    // Unwrapped folder matching a custom managed mod's top-level folder is anchored.
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "wrapped_custom_managed_loader",
            &["Addon-v2/MyCustomLoader/scripts/fix.lua"],
            &["MyCustomLoader/core/loader.dll"],
        ),
        ["MyCustomLoader/scripts/fix.lua"]
    );
}

#[test]
fn recomp_nrm_otr_and_o2r_packages_route_to_mods_and_preserve_casing() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("zelda64recomp");
    touch(&game, "Zelda64Recompiled");

    // Bare .nrm package lands in mods/.
    assert_eq!(
        import_paths(tmp.path(), &game, "bare_nrm", &["cool.nrm"], &[]),
        ["mods/cool.nrm"]
    );

    // Single version wrapper around .nrm + sidecar files unwraps into mods/.
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "wrapped_nrm",
            &[
                "CoolMod_v1.2/cool.nrm",
                "CoolMod_v1.2/README.md",
                "CoolMod_v1.2/thumb.png",
                "CoolMod_v1.2/manifest.json",
            ],
            &[],
        ),
        [
            "mods/README.md",
            "mods/cool.nrm",
            "mods/manifest.json",
            "mods/thumb.png",
        ]
    );

    // Already wrapped in mods/ stays in mods/ without doubling.
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "already_in_mods",
            &["mods/cool.nrm"],
            &[],
        ),
        ["mods/cool.nrm"]
    );

    // Arbitrary subfolder alongside .nrm is not flattened or rerouted blindly.
    assert_eq!(
        import_paths(
            tmp.path(),
            &game,
            "nrm_with_subfolder",
            &["cool.nrm", "extra/sub.bin"],
            &[],
        ),
        ["cool.nrm", "extra/sub.bin"]
    );

    // HarbourMasters / libultraship .otr and .o2r packages preserve existing `Mods/` casing.
    let soh = tmp.path().join("shipwright");
    touch(&soh, "soh.elf");
    touch(&soh, "Mods/placeholder.txt");
    assert_eq!(
        import_paths(
            tmp.path(),
            &soh,
            "soh_otr_o2r",
            &["HDPack_v2/textures.otr", "HDPack_v2/models.o2r"],
            &[],
        ),
        ["Mods/models.o2r", "Mods/textures.otr"]
    );
}

fn write_file(root: &Path, rel: &str, contents: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

fn import_files(
    root: &Path,
    game: &Path,
    name: &str,
    files: &[(&str, &[u8])],
    mod_files: &[&str],
) -> Vec<String> {
    let unpacked = root.join(format!("unpacked_{name}"));
    for (rel, body) in files {
        write_file(&unpacked, rel, body);
    }
    let existing: Vec<String> = mod_files.iter().map(|s| (*s).to_string()).collect();
    let content = content_root_with_mods(&unpacked, game, &existing);
    let prefix = target_prefix_with_mods(&content, game, &existing);
    let tree = root.join(format!("tree_{name}"));
    import(&content, &tree, game, |rel| Some(prefixed(&prefix, rel))).unwrap();
    walk_files(&tree)
        .unwrap()
        .into_iter()
        .map(|(rel, _)| rel)
        .collect()
}

#[test]
fn recomp_mod_ini_layouts_preserve_safe_mods_hierarchy() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("unleashed");
    touch(&game, "UnleashedRecomp");
    let hedge_titled = b"[Desc]\nTitle=\"Shadow Unleashed\"\nVersion=\"1.0\"\n";
    let hedge_main = b"[Main]\nIncludeDir0=\".\"\n";

    // Existing mods/<folder>/mod.ini stays untouched.
    assert_eq!(
        import_files(
            tmp.path(),
            &game,
            "existing_mods_folder",
            &[
                ("mods/ShadowUnleashed/mod.ini", hedge_titled),
                ("mods/ShadowUnleashed/disk/bb.ar", b"x"),
            ],
            &[],
        ),
        [
            "mods/ShadowUnleashed/disk/bb.ar",
            "mods/ShadowUnleashed/mod.ini",
        ]
    );

    // <ModFolder>/mod.ini without mods/ wrapper lands inside mods/<ModFolder>/.
    assert_eq!(
        import_files(
            tmp.path(),
            &game,
            "unwrapped_mod_folder",
            &[
                ("ShadowUnleashed/mod.ini", hedge_titled),
                ("ShadowUnleashed/disk/bb.ar", b"x"),
            ],
            &[],
        ),
        [
            "mods/ShadowUnleashed/disk/bb.ar",
            "mods/ShadowUnleashed/mod.ini",
        ]
    );

    // Version wrapper around <ModFolder>/mod.ini unwraps only the version folder.
    assert_eq!(
        import_files(
            tmp.path(),
            &game,
            "version_wrapped_mod_folder",
            &[
                ("Release_v1.2/ShadowUnleashed/mod.ini", hedge_titled),
                ("Release_v1.2/ShadowUnleashed/disk/bb.ar", b"x"),
            ],
            &[],
        ),
        [
            "mods/ShadowUnleashed/disk/bb.ar",
            "mods/ShadowUnleashed/mod.ini",
        ]
    );

    // Loose HedgeModManager mod.ini at archive root never overwrites game_dir/mod.ini.
    assert_eq!(
        import_files(
            tmp.path(),
            &game,
            "loose_ini_titled",
            &[("mod.ini", hedge_titled), ("disk/bb.ar", b"x")],
            &[],
        ),
        [
            "mods/Shadow Unleashed/disk/bb.ar",
            "mods/Shadow Unleashed/mod.ini",
        ]
    );

    // Loose HedgeModManager mod.ini with [Main] and no Title falls back safely to mods/mod/.
    assert_eq!(
        import_files(
            tmp.path(),
            &game,
            "loose_ini_untitled",
            &[("mod.ini", hedge_main), ("disk/bb.ar", b"x")],
            &[],
        ),
        ["mods/mod/disk/bb.ar", "mods/mod/mod.ini"]
    );

    // Existing `Mods/` casing in game_dir is preserved.
    let cased = tmp.path().join("unleashed_cased");
    touch(&cased, "UnleashedRecomp");
    touch(&cased, "Mods/keep.txt");
    assert_eq!(
        import_files(
            tmp.path(),
            &cased,
            "cased_mod_folder",
            &[("ShadowUnleashed/mod.ini", hedge_titled)],
            &[],
        ),
        ["Mods/ShadowUnleashed/mod.ini"]
    );
}

#[test]
fn non_recomp_archives_with_mod_ini_are_not_hijacked_into_mods() {
    let tmp = tempfile::tempdir().unwrap();
    let hedge_ini = b"[Desc]\nTitle=\"Metadata\"\n";
    let generic_ini = b"[Settings]\nEnabled=1\n";

    // Plain config mod.ini without [Desc] or [Main] is left untouched.
    let plain = tmp.path().join("plain");
    touch(&plain, "Game.exe");
    assert_eq!(
        import_files(
            tmp.path(),
            &plain,
            "generic_ini",
            &[("mod.ini", generic_ini), ("assets/a.bin", b"x")],
            &[],
        ),
        ["assets/a.bin", "mod.ini"]
    );
    assert_eq!(
        import_files(
            tmp.path(),
            &plain,
            "generic_ini_subdir",
            &[
                ("ConfigMod/mod.ini", generic_ini),
                ("ConfigMod/a.bin", b"x")
            ],
            &[],
        ),
        ["ConfigMod/a.bin", "ConfigMod/mod.ini"]
    );

    // Bethesda game: Data/foo.esp (root or wrapped) and loose foo.esp must NOT route into mods/.
    let skyrim = tmp.path().join("skyrim");
    touch(&skyrim, "SkyrimSE.exe");
    touch(&skyrim, "Data/Skyrim.esm");
    assert_eq!(
        import_files(
            tmp.path(),
            &skyrim,
            "bethesda_data_with_ini",
            &[("mod.ini", hedge_ini), ("Data/foo.esp", b"x")],
            &[],
        ),
        ["Data/foo.esp", "mod.ini"]
    );
    assert_eq!(
        import_files(
            tmp.path(),
            &skyrim,
            "bethesda_wrapped_data_with_ini",
            &[("MyMod/mod.ini", hedge_ini), ("MyMod/Data/foo.esp", b"x")],
            &[],
        ),
        ["Data/foo.esp", "mod.ini"]
    );
    assert_eq!(
        import_files(
            tmp.path(),
            &skyrim,
            "bethesda_loose_esp_with_ini",
            &[("mod.ini", hedge_ini), ("foo.esp", b"x")],
            &[],
        ),
        ["Data/foo.esp", "Data/mod.ini"]
    );

    // Proxy DLL (dinput8.dll) with mod.ini (root or wrapped) stays at game root.
    assert_eq!(
        import_files(
            tmp.path(),
            &plain,
            "proxy_dll_with_ini",
            &[("mod.ini", hedge_ini), ("dinput8.dll", b"x")],
            &[],
        ),
        ["dinput8.dll", "mod.ini"]
    );
    assert_eq!(
        import_files(
            tmp.path(),
            &plain,
            "wrapped_proxy_dll_with_ini",
            &[("MyMod/mod.ini", hedge_ini), ("MyMod/dinput8.dll", b"x")],
            &[],
        ),
        ["dinput8.dll", "mod.ini"]
    );

    // BepInEx archive with mod.ini (root or wrapped) stays at game root.
    assert_eq!(
        import_files(
            tmp.path(),
            &plain,
            "bepinex_with_ini",
            &[("mod.ini", hedge_ini), ("BepInEx/plugins/Test.dll", b"x"),],
            &[],
        ),
        ["BepInEx/plugins/Test.dll", "mod.ini"]
    );
    assert_eq!(
        import_files(
            tmp.path(),
            &plain,
            "wrapped_bepinex_with_ini",
            &[
                ("MyMod/mod.ini", hedge_ini),
                ("MyMod/BepInEx/plugins/Test.dll", b"x"),
            ],
            &[],
        ),
        ["BepInEx/plugins/Test.dll", "mod.ini"]
    );

    // Unreal Engine archive with mod.ini (mirrored or loose .pak) never routes into mods/.
    let unreal = unreal_game(tmp.path());
    assert_eq!(
        import_files(
            tmp.path(),
            &unreal,
            "unreal_mirrored_with_ini",
            &[
                ("mod.ini", hedge_ini),
                ("Pal/Content/Paks/~mods/x.pak", b"x"),
            ],
            &[],
        ),
        ["Pal/Content/Paks/~mods/x.pak", "mod.ini"]
    );
    assert_eq!(
        import_files(
            tmp.path(),
            &unreal,
            "unreal_wrapped_mirrored_with_ini",
            &[
                ("MyMod/mod.ini", hedge_ini),
                ("MyMod/Pal/Content/Paks/~mods/x.pak", b"x"),
            ],
            &[],
        ),
        ["Pal/Content/Paks/~mods/x.pak", "mod.ini"]
    );
    assert_eq!(
        import_files(
            tmp.path(),
            &unreal,
            "unreal_loose_pak_with_ini",
            &[("mod.ini", hedge_ini), ("x.pak", b"x")],
            &[],
        ),
        ["mod.ini", "x.pak"]
    );

    // PSARC archive with mod.ini (mirrored or loose .psarc) never routes into mods/.
    let tsushima = tmp.path().join("tsushima_ini");
    touch(&tsushima, "GhostOfTsushima.exe");
    touch(&tsushima, "cache_pc/psarc/base.psarc");
    assert_eq!(
        import_files(
            tmp.path(),
            &tsushima,
            "psarc_mirrored_with_ini",
            &[("mod.ini", hedge_ini), ("cache_pc/psarc/a.psarc", b"x")],
            &[],
        ),
        ["cache_pc/psarc/a.psarc", "mod.ini"]
    );
    assert_eq!(
        import_files(
            tmp.path(),
            &tsushima,
            "psarc_loose_with_ini",
            &[("mod.ini", hedge_ini), ("a.psarc", b"x")],
            &[],
        ),
        ["a.psarc", "mod.ini"]
    );
}
