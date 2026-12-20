use super::*;

#[test]
fn parses_scummvm_ini_sections_tags_shared_paths_and_skips_non_game_sections() {
    let tmp = tempfile::tempdir().unwrap();
    let blade_dir = tmp.path().join("Blade Runner");
    let iceman_dir = tmp.path().join("Codename Iceman (DOS)");
    let missing_dir = tmp.path().join("Missing Game");
    std::fs::create_dir_all(&blade_dir).unwrap();
    std::fs::create_dir_all(&iceman_dir).unwrap();

    let ini = format!(
        "\u{feff}# ScummVM config\n\
         [scummvm]\n\
         gfx_mode=opengl\n\
         versioninfo=2.9.0\n\
         \n\
         [cloud]\n\
         storage=none\n\
         \n\
         [keymapper]\n\
         keymap_global_MENU=F5\n\
         \n\
         [bladerunner-win]\n\
         description=Blade Runner (Windows/English)\n\
         engineid=bladerunner\n\
         gameid=bladerunner\n\
         path={}\n\
         \n\
         [bladerunner-final-win]\n\
         description=Blade Runner with restored content (Windows/English)\n\
         engineid=bladerunner\n\
         gameid=bladerunner-final\n\
         path={}\n\
         \n\
         [iceman]\n\
         description=Codename: Iceman (DOS/English)\n\
         engineid=sci\n\
         gameid=iceman\n\
         path={}\n\
         \n\
         [tentacle-cd]\n\
         description=Day of the Tentacle (CD/DOS/English)\n\
         engineid=scumm\n\
         gameid=tentacle\n\
         path={}\n",
        blade_dir.display(),
        blade_dir.display(),
        iceman_dir.display(),
        missing_dir.display()
    );
    let cfg = tmp.path().join("scummvm.ini");
    std::fs::write(&cfg, ini).unwrap();

    let res = plan(&[ScummvmConfigLocation {
        source: ScummvmConfigSource::System,
        path: cfg.clone(),
    }])
    .unwrap();
    assert!(res.warnings.is_empty());
    assert_eq!(res.games.len(), 4);

    assert_eq!(res.games[0].target, "bladerunner-win");
    assert_eq!(res.games[0].title, "Blade Runner");
    assert_eq!(res.games[0].tags, ["Windows", "English"]);
    assert_eq!(res.games[0].path, blade_dir);
    assert!(res.games[0].path_exists);
    assert_eq!(res.games[0].game_id.as_deref(), Some("bladerunner"));
    assert_eq!(res.games[0].engine_id.as_deref(), Some("bladerunner"));

    assert_eq!(res.games[1].target, "bladerunner-final-win");
    assert_eq!(res.games[1].title, "Blade Runner with restored content");
    assert_eq!(res.games[1].path, blade_dir);
    assert!(res.games[1].path_exists);

    assert_eq!(res.games[2].target, "iceman");
    assert_eq!(res.games[2].title, "Codename: Iceman");
    assert_eq!(res.games[2].tags, ["DOS", "English"]);
    assert!(res.games[2].path_exists);

    assert_eq!(res.games[3].target, "tentacle-cd");
    assert_eq!(res.games[3].title, "Day of the Tentacle");
    assert_eq!(res.games[3].tags, ["CD", "DOS", "English"]);
    assert!(!res.games[3].path_exists);
}

#[test]
fn resolves_custom_config_file_and_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    let empty = root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert_eq!(resolve_custom(&empty), None);

    let direct = root.join("scummvm-dir");
    std::fs::create_dir_all(&direct).unwrap();
    let ini = direct.join("scummvm.ini");
    std::fs::write(&ini, "[scummvm]\n").unwrap();
    assert_eq!(resolve_custom(&direct), Some(ini.clone()));
    assert_eq!(resolve_custom(&ini), Some(ini));

    let mac_dir = root.join("Prefs");
    std::fs::create_dir_all(&mac_dir).unwrap();
    let mac_file = mac_dir.join("ScummVM Preferences");
    std::fs::write(&mac_file, "[scummvm]\n").unwrap();
    assert_eq!(resolve_custom(&mac_dir), Some(mac_file.clone()));
    assert_eq!(resolve_custom(&mac_file), Some(mac_file));

    let fp_root = root.join("org.scummvm.ScummVM");
    let fp_ini = fp_root.join("config/scummvm/scummvm.ini");
    std::fs::create_dir_all(fp_ini.parent().unwrap()).unwrap();
    std::fs::write(&fp_ini, "[scummvm]\n").unwrap();
    assert_eq!(resolve_custom(&fp_root), Some(fp_ini));
}

#[test]
fn plan_deduplicates_targets_across_multiple_configs() {
    let tmp = tempfile::tempdir().unwrap();
    let sys_ini = tmp.path().join("sys.ini");
    let fp_ini = tmp.path().join("fp.ini");
    std::fs::write(
        &sys_ini,
        "[scummvm]\n[monkey]\ndescription=Monkey Island (DOS/English)\npath=/sys\n",
    )
    .unwrap();
    std::fs::write(
        &fp_ini,
        "[scummvm]\n[monkey]\ndescription=Monkey Island (Flatpak)\npath=/fp\n[loom]\ndescription=Loom (DOS/English)\npath=/loom\n",
    )
    .unwrap();

    let res = plan(&[
        ScummvmConfigLocation {
            source: ScummvmConfigSource::System,
            path: sys_ini.clone(),
        },
        ScummvmConfigLocation {
            source: ScummvmConfigSource::Flatpak,
            path: fp_ini.clone(),
        },
    ])
    .unwrap();
    assert_eq!(res.games.len(), 2);
    assert_eq!(res.games[0].target, "monkey");
    assert_eq!(res.games[0].config_path, sys_ini);
    assert_eq!(res.games[1].target, "loom");
    assert_eq!(res.games[1].config_path, fp_ini);
}
