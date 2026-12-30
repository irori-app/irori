use super::*;

#[test]
fn proxy_dlls_join_the_users_overrides() {
    let mut env = std::collections::BTreeMap::new();
    env.insert(
        "WINEDLLOVERRIDES".to_string(),
        "winhttp=b;d3d11=n".to_string(),
    );
    add_proxy_overrides(&["dinput8".into(), "winhttp".into()], &mut env);
    assert_eq!(env["WINEDLLOVERRIDES"], "d3d11=n;dinput8=n,b;winhttp=n,b");
    let mut empty = std::collections::BTreeMap::new();
    add_proxy_overrides(&[], &mut empty);
    assert!(empty.is_empty());
}

#[test]
fn script_extender_loaders_are_found_in_the_game_or_a_mod() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = vec![("skse".to_string(), vec!["SKSE64_Loader.exe".to_string()])];
    assert_eq!(
        find_loader(tmp.path(), &mods, "skse64_loader.exe").as_deref(),
        Some("SKSE64_Loader.exe")
    );
    std::fs::write(tmp.path().join("skse64_loader.EXE"), b"MZ").unwrap();
    assert_eq!(
        find_loader(tmp.path(), &mods, "skse64_loader.exe").as_deref(),
        Some("skse64_loader.EXE")
    );
    assert_eq!(find_loader(tmp.path(), &[], "f4se_loader.exe"), None);
}

#[test]
fn nexus_domains_come_from_choice_mods_or_title() {
    let mut list = ModList::default();
    assert_eq!(nexus_domain_of(&list, "Stardew Valley"), "stardewvalley");
    list.mods.push(ModEntry {
        source: ModSource::Nexus {
            domain: "skyrimspecialedition".into(),
            mod_id: 1,
            file_id: 2,
        },
        ..new_entry(
            "SkyUI".into(),
            None,
            ModSource::Archive {
                file_name: String::new(),
            },
        )
    });
    assert_eq!(
        nexus_domain_of(&list, "The Elder Scrolls V: Skyrim Special Edition"),
        "skyrimspecialedition"
    );
    list.nexus_domain = Some("skyrim".into());
    assert_eq!(nexus_domain_of(&list, "x"), "skyrim");
}

#[test]
fn archive_names_drop_nexus_suffixes() {
    assert_eq!(
        name_from_archive("SkyUI_5_2_SE-12604-5-2SE-1572000000.7z"),
        "SkyUI 5 2 SE"
    );
    assert_eq!(name_from_archive("Better-Bags-1.2.zip"), "Better-Bags-1.2");
    assert_eq!(name_from_archive(".zip"), "Mod");
}

#[test]
fn nxm_registration_avoids_nix_store_paths_and_quotes_windows_commands() {
    let nix = irori_core_io::host::resolve_external_command(
        None,
        None,
        None,
        Some(Path::new(
            "/nix/store/abc-irori-unwrapped/bin/.irori-wrapped",
        )),
        None,
        Some(Path::new("/home/u")),
        true,
    )
    .unwrap();
    #[cfg(target_os = "linux")]
    {
        let entry = irori_extras::shortcuts::desktop::nxm_handler_entry(&nix.into());
        assert!(entry.contains("Exec=irori %u\n"), "{entry}");
        assert!(!entry.contains("/nix/store/"), "{entry}");
    }
    #[cfg(not(target_os = "linux"))]
    assert_eq!(nix.program, "irori");

    let win = irori_core_io::host::ExternalCommand {
        program: r"C:\Program Files\Irori\irori.exe".into(),
        args: vec![],
        working_dir: None,
    };
    assert_eq!(
        nxm_windows_command(&win),
        r#""C:\Program Files\Irori\irori.exe" "%1""#
    );
}

#[test]
fn fomod_target_prefix_falls_back_to_layout_rules_for_non_bethesda_games() {
    let tmp = tempfile::tempdir().unwrap();
    let touch = |root: &Path, rel: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    };

    let bethesda = tmp.path().join("skyrim");
    touch(&bethesda, "Data/Skyrim.esm");
    let bethesda_built = tmp.path().join("skyrim_built");
    touch(&bethesda_built, "custom/file.ini");
    assert_eq!(fomod_target_prefix(&bethesda_built, &bethesda, &[]), "Data");

    let tsushima = tmp.path().join("tsushima");
    touch(&tsushima, "cache_pc/psarc/base.psarc");
    let loose_built = tmp.path().join("tsushima_loose");
    touch(&loose_built, "gapack_bitmaps_z_Colorful_maps.psarc");
    assert_eq!(
        fomod_target_prefix(&loose_built, &tsushima, &[]),
        "cache_pc/psarc"
    );

    let mirrored_built = tmp.path().join("tsushima_mirrored");
    touch(&mirrored_built, "cache_pc/psarc/mod.psarc");
    assert_eq!(fomod_target_prefix(&mirrored_built, &tsushima, &[]), "");

    let unity = tmp.path().join("unity");
    touch(&unity, "Game.exe");
    let plugin_built = tmp.path().join("unity_plugin");
    touch(&plugin_built, "plugins/AlwaysCompass.dll");
    let installed_mods = vec![
        "BepInEx/core/BepInEx.dll".to_string(),
        "BepInEx/plugins/Other.dll".to_string(),
    ];
    assert_eq!(
        fomod_target_prefix(&plugin_built, &unity, &installed_mods),
        "BepInEx"
    );
}

#[test]
fn effective_mod_files_excludes_disabled_paths_case_insensitively() {
    let files = vec![
        "Data/Textures/HUD.dds".to_string(),
        "Data/Meshes/Sword.nif".to_string(),
    ];
    let excluded = vec!["data/textures/hud.dds".to_string()];
    let remaining = effective_mod_files(files, Some(&excluded));
    assert_eq!(remaining, vec!["Data/Meshes/Sword.nif"]);
    let conflicts = irori_mods::conflicts::find(
        &[
            ("a", &remaining),
            ("b", &["Data/Textures/HUD.dds".to_string()]),
        ],
        |_| false,
    );
    assert!(conflicts.is_empty());
}

#[test]
fn enabled_mod_paths_omits_replaced_disabled_and_excluded_files() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = ModLibrary::new(tmp.path().join("mods"));
    let app = irori_settings_schema::AppSettings::default();
    let mut list = ModList::default();

    let add_mod = |lib: &ModLibrary, list: &mut ModList, name: &str, files: &[&str]| -> String {
        let staging = lib.staging().unwrap();
        let tree = staging.path().join("tree");
        for rel in files {
            let p = tree.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        lib.add(
            list,
            &tree,
            new_entry(
                name.into(),
                None,
                ModSource::Archive {
                    file_name: format!("{name}.zip"),
                },
            ),
            None,
            &app,
        )
        .unwrap()
    };

    let loader_id = add_mod(
        &lib,
        &mut list,
        "BepInExPack",
        &["BepInEx/core/BepInEx.dll", "winhttp.dll"],
    );
    let old_flat_id = add_mod(&lib, &mut list, "AlwaysCompass", &["AlwaysCompass.dll"]);
    let disabled_id = add_mod(&lib, &mut list, "DisabledMod", &["Other/mod.dll"]);
    list.mods
        .iter_mut()
        .find(|m| m.id == disabled_id)
        .unwrap()
        .enabled = false;
    list.disabled_files
        .insert(loader_id, vec!["winhttp.dll".to_string()]);

    let paths = enabled_mod_paths(&lib, &list, Some(&old_flat_id));
    assert_eq!(paths, vec!["BepInEx/core/BepInEx.dll"]);
}
