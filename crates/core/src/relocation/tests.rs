use super::*;

fn linux_roots(base: &Path, name: &str) -> (Paths, RecordedRoots) {
    let home = base.join(name);
    let paths = Paths {
        config: home.join(".config/irori"),
        data: home.join(".local/share/irori"),
        cache: home.join(".cache/irori"),
    };
    let roots = RecordedRoots::from_parts(&paths, Some(&home), None, Some(base));
    (paths, roots)
}

#[test]
fn relocates_appimage_home_across_config_mods_and_vulkan_layers() {
    let tmp = tempfile::tempdir().unwrap();
    let old_base = tmp.path().join("Downloads");
    let new_base = tmp.path().join("Documents");
    let (old_paths, old_roots) = linux_roots(&old_base, "Irori.AppImage.home");
    let (new_paths, new_roots) = linux_roots(&new_base, "Irori.AppImage.home");

    // Seed initial state in old location.
    std::fs::create_dir_all(old_paths.state_dir()).unwrap();
    json_store::write(
        &old_paths.state_dir().join(ROOTS_FILE),
        &RootsState {
            current: old_roots.clone(),
            previous_homes: Vec::new(),
        },
    )
    .unwrap();

    let old_home = &old_roots.home;
    let new_home = &new_roots.home;

    json_store::write(
        &old_paths.settings_file(),
        &serde_json::json!({
            "defaultInstallPath": format!("{old_home}/Games/Irori"),
            "defaultWinePrefixDir": format!("{old_home}/Games/Irori/Prefixes"),
            "iroriExtrasPath": format!("{old_home}/Downloads/Irori"),
            "iroriRomFolderSystems": {
                format!("{old_home}/ROMs/ps2"): "ps2",
                "/mnt/external/roms": "gc"
            },
            "wineVersion": {
                "bin": format!("'{old_home}/.local/share/irori/tools/proton/GE/proton'"),
                "name": "GE-Proton"
            },
            "enviromentOptions": [
                {"key": "CUSTOM", "value": format!("WINEPREFIX={old_home}/Games/Irori/Prefixes/X")}
            ]
        }),
    )
    .unwrap();

    json_store::write(
        &old_paths.config.join("stores/gog/installed.json"),
        &serde_json::json!({
            "installed": [
                {"appName": "1", "install_path": format!("{old_home}/Games/Irori/Hades")},
                {"appName": "2", "install_path": "/mnt/external/Hades2"},
                {"appName": "3", "install_path": format!("{old_home}2/ShouldNotTouch")}
            ]
        }),
    )
    .unwrap();

    // Deployed mod manifest under data/mods/<game>/deployment.json.
    json_store::write(
        &old_paths.data.join("mods/gog-1/deployment.json"),
        &serde_json::json!({
            "gameDir": format!("{old_home}/Games/Irori/Hades"),
            "applied": {"kind": "overlay", "upper": format!("{old_home}/.local/share/irori/mods/gog-1/.written")},
            "files": [{"rel": "a.pak", "source": format!("{old_home}/.local/share/irori/mods/gog-1/m1/files/a.pak")}]
        }),
    )
    .unwrap();

    // Vulkan implicit layer manifest inside `.home/.local/share/vulkan/implicit_layer.d/`.
    let layer_file =
        Path::new(old_home).join(".local/share/vulkan/implicit_layer.d/afmf-linux.json");
    json_store::write(
        &layer_file,
        &serde_json::json!({
            "file_format_version": "1.0.0",
            "layer": {
                "name": "VK_LAYER_AFMF",
                "library_path": format!("{old_home}/.local/lib/afmf-linux/libafmf-linux.so")
            }
        }),
    )
    .unwrap();

    // Sealed login file (no paths inside) must stay byte-identical.
    let sealed_path = old_paths.config.join("stores/gog/auth.json");
    let sealed_raw = br#"{"irori_sealed":1,"nonce":"AAAA","data":"BBBB"}"#;
    json_store::write_bytes(&sealed_path, sealed_raw).unwrap();

    // Move the `.home` directory to Documents.
    std::fs::create_dir_all(&new_base).unwrap();
    std::fs::rename(&old_roots.home, &new_roots.home).unwrap();

    let (report, history) =
        relocate_in(&new_paths, &new_roots, None, cfg!(windows), |p| p.exists());
    assert_eq!(report.failed_writes, 0);
    assert_eq!(report.rewritten_files, 4);
    assert_eq!(history.previous_homes, vec![old_home.clone()]);

    let settings: Value = json_store::read(&new_paths.settings_file())
        .unwrap()
        .unwrap();
    assert_eq!(
        settings["defaultInstallPath"],
        format!("{new_home}/Games/Irori")
    );
    assert_eq!(
        settings["defaultWinePrefixDir"],
        format!("{new_home}/Games/Irori/Prefixes")
    );
    assert_eq!(
        settings["wineVersion"]["bin"],
        format!("'{new_home}/.local/share/irori/tools/proton/GE/proton'")
    );
    assert_eq!(
        settings["enviromentOptions"][0]["value"],
        format!("WINEPREFIX={new_home}/Games/Irori/Prefixes/X")
    );
    assert_eq!(
        settings["iroriRomFolderSystems"][format!("{new_home}/ROMs/ps2")],
        "ps2"
    );
    assert_eq!(
        settings["iroriRomFolderSystems"]["/mnt/external/roms"],
        "gc"
    );

    let gog: Value = json_store::read(&new_paths.config.join("stores/gog/installed.json"))
        .unwrap()
        .unwrap();
    assert_eq!(
        gog["installed"][0]["install_path"],
        format!("{new_home}/Games/Irori/Hades")
    );
    assert_eq!(gog["installed"][1]["install_path"], "/mnt/external/Hades2");
    assert_eq!(
        gog["installed"][2]["install_path"],
        format!("{old_home}2/ShouldNotTouch")
    );

    let deployment: Value = json_store::read(&new_paths.data.join("mods/gog-1/deployment.json"))
        .unwrap()
        .unwrap();
    assert_eq!(
        deployment["gameDir"],
        format!("{new_home}/Games/Irori/Hades")
    );
    assert_eq!(
        deployment["applied"]["upper"],
        format!("{new_home}/.local/share/irori/mods/gog-1/.written")
    );

    let moved_layer: Value = json_store::read(
        &Path::new(new_home).join(".local/share/vulkan/implicit_layer.d/afmf-linux.json"),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        moved_layer["layer"]["library_path"],
        format!("{new_home}/.local/lib/afmf-linux/libafmf-linux.so")
    );

    assert_eq!(
        std::fs::read(new_paths.config.join("stores/gog/auth.json")).unwrap(),
        sealed_raw
    );
}

#[test]
fn conditional_appimage_dir_heals_moved_sibling_games_without_touching_unrelated_files() {
    let tmp = tempfile::tempdir().unwrap();
    let old_container = tmp.path().join("Downloads/IroriBundle");
    let new_container = tmp.path().join("Documents/IroriBundle");
    let (old_paths, old_roots) = linux_roots(&old_container, "Irori.AppImage.home");
    let (new_paths, new_roots) = linux_roots(&new_container, "Irori.AppImage.home");

    std::fs::create_dir_all(old_paths.state_dir()).unwrap();
    json_store::write(
        &old_paths.state_dir().join(ROOTS_FILE),
        &RootsState {
            current: old_roots.clone(),
            previous_homes: Vec::new(),
        },
    )
    .unwrap();

    // Sibling game moved with container; unrelated file left behind in old container.
    let moved_game_old = old_container.join("Games/Celeste");
    let left_behind = old_container.join("OtherStuff/KeepMe");
    std::fs::create_dir_all(&left_behind).unwrap();

    json_store::write(
        &old_paths.config.join("stores/gog/installed.json"),
        &serde_json::json!({
            "installed": [
                {"appName": "1", "install_path": moved_game_old.to_string_lossy()},
                {"appName": "2", "install_path": left_behind.to_string_lossy()}
            ]
        }),
    )
    .unwrap();

    std::fs::create_dir_all(new_container.join("Games/Celeste")).unwrap();
    std::fs::rename(&old_roots.home, &new_roots.home).unwrap();

    let (report, _) = relocate_in(&new_paths, &new_roots, None, cfg!(windows), |p| p.exists());
    assert_eq!(report.rewritten_files, 1);

    let gog: Value = json_store::read(&new_paths.config.join("stores/gog/installed.json"))
        .unwrap()
        .unwrap();
    assert_eq!(
        gog["installed"][0]["install_path"],
        new_container
            .join("Games/Celeste")
            .to_string_lossy()
            .as_ref()
    );
    assert_eq!(
        gog["installed"][1]["install_path"],
        left_behind.to_string_lossy().as_ref(),
        "paths still existing in the old parent folder must not be rewritten"
    );
}

#[test]
fn chained_moves_and_persisted_previous_homes_survive_restarts() {
    let tmp = tempfile::tempdir().unwrap();
    let (p1, r1) = linux_roots(&tmp.path().join("a"), "Irori.AppImage.home");
    let (p2, r2) = linux_roots(&tmp.path().join("b"), "Irori.AppImage.home");
    let (p3, r3) = linux_roots(&tmp.path().join("c"), "Irori.AppImage.home");

    std::fs::create_dir_all(p1.state_dir()).unwrap();
    json_store::write(
        &p1.settings_file(),
        &serde_json::json!({"defaultWinePrefixDir": format!("{}/Games/Irori/Prefixes", r1.home)}),
    )
    .unwrap();

    // Launch 1 in a/: writes initial roots.json.
    let (rep1, _) = relocate_in(&p1, &r1, None, cfg!(windows), |p| p.exists());
    assert_eq!(rep1.rewritten_files, 0);

    // Move a -> b and launch.
    std::fs::create_dir_all(tmp.path().join("b")).unwrap();
    std::fs::rename(&r1.home, &r2.home).unwrap();
    let (rep2, _) = relocate_in(&p2, &r2, None, cfg!(windows), |p| p.exists());
    assert_eq!(rep2.rewritten_files, 1);

    // Move b -> c without editing settings, launch again.
    std::fs::create_dir_all(tmp.path().join("c")).unwrap();
    std::fs::rename(&r2.home, &r3.home).unwrap();
    let (rep3, _) = relocate_in(&p3, &r3, None, cfg!(windows), |p| p.exists());
    assert_eq!(rep3.rewritten_files, 1);

    // Second launch in c/ (no move): history still remembers both a and b!
    let (rep4, history) = relocate_in(&p3, &r3, None, cfg!(windows), |p| p.exists());
    assert_eq!(rep4.rewritten_files, 0);
    assert_eq!(
        history.previous_homes,
        vec![r2.home.clone(), r1.home.clone()]
    );

    let from_a = PathBuf::from(&r1.home).join("Documents");
    assert_eq!(
        remap_home_path_with(
            &from_a,
            &history.previous_homes,
            &history.current_home,
            cfg!(windows)
        ),
        Some(PathBuf::from(&r3.home).join("Documents"))
    );

    let settings: Value = json_store::read(&p3.settings_file()).unwrap().unwrap();
    assert_eq!(
        settings["defaultWinePrefixDir"],
        format!("{}/Games/Irori/Prefixes", r3.home)
    );
}

#[test]
fn bootstrap_inference_heals_already_moved_and_version_renamed_appimage_home() {
    let tmp = tempfile::tempdir().unwrap();
    let old_home = "/home/user/Downloads/Irori-1.4.0-x86_64.AppImage.home";
    let new_base = tmp.path().join("Documents");
    let (new_paths, new_roots) = linux_roots(&new_base, "Irori-1.5.0-x86_64.AppImage.home");

    std::fs::create_dir_all(&new_paths.config).unwrap();
    json_store::write(
        &new_paths.settings_file(),
        &serde_json::json!({
            "defaultInstallPath": format!("{old_home}/Games/Irori"),
            "defaultWinePrefixDir": format!("{old_home}/Games/Irori/Prefixes")
        }),
    )
    .unwrap();

    // No `state/roots.json` exists yet, simulating a user who moved before updating.
    let (report, history) =
        relocate_in(&new_paths, &new_roots, None, cfg!(windows), |p| p.exists());
    assert_eq!(report.rewritten_files, 1);
    assert_eq!(history.previous_homes, vec![old_home.to_string()]);

    let settings: Value = json_store::read(&new_paths.settings_file())
        .unwrap()
        .unwrap();
    assert_eq!(
        settings["defaultWinePrefixDir"],
        format!("{}/Games/Irori/Prefixes", new_roots.home)
    );
}

#[test]
fn windows_portable_relocation_handles_escaped_backslashes_and_case() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::under(tmp.path());
    let old_roots = RecordedRoots {
        home: r"C:\Users\Alice".into(),
        portable_root: r"C:\Downloads\Irori-portable".into(),
        appimage_dir: String::new(),
        config: r"C:\Downloads\Irori-portable\config".into(),
        data: r"C:\Downloads\Irori-portable\data".into(),
        cache: r"C:\Downloads\Irori-portable\cache".into(),
    };
    let new_roots = RecordedRoots {
        home: r"C:\Users\Bob".into(),
        portable_root: r"D:\Games\Irori-portable".into(),
        appimage_dir: String::new(),
        config: r"D:\Games\Irori-portable\config".into(),
        data: r"D:\Games\Irori-portable\data".into(),
        cache: r"D:\Games\Irori-portable\cache".into(),
    };

    std::fs::create_dir_all(paths.state_dir()).unwrap();
    json_store::write(
        &paths.state_dir().join(ROOTS_FILE),
        &RootsState {
            current: old_roots,
            previous_homes: Vec::new(),
        },
    )
    .unwrap();
    json_store::write(
        &paths.settings_file(),
        &serde_json::json!({
            "defaultInstallPath": r"c:\downloads\irori-portable\Games",
            "iroriExtrasPath": r"C:\Downloads\Irori-portable\Downloads"
        }),
    )
    .unwrap();

    let (report, _) = relocate_in(&paths, &new_roots, None, true, |_| false);
    assert_eq!(report.rewritten_files, 1);

    let settings: Value = json_store::read(&paths.settings_file()).unwrap().unwrap();
    assert_eq!(
        settings["defaultInstallPath"],
        r"D:\Games\Irori-portable\Games"
    );
    assert_eq!(
        settings["iroriExtrasPath"],
        r"D:\Games\Irori-portable\Downloads"
    );
}

#[cfg(unix)]
#[test]
fn symlinks_inside_config_are_never_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let old_base = tmp.path().join("old");
    let new_base = tmp.path().join("new");
    let (_, old_roots) = linux_roots(&old_base, "Irori.AppImage.home");
    let (new_paths, new_roots) = linux_roots(&new_base, "Irori.AppImage.home");

    std::fs::create_dir_all(new_paths.state_dir()).unwrap();
    json_store::write(
        &new_paths.state_dir().join(ROOTS_FILE),
        &RootsState {
            current: old_roots.clone(),
            previous_homes: Vec::new(),
        },
    )
    .unwrap();

    let outside = tmp.path().join("outside.json");
    let original = format!(r#"{{"path":"{}/Games"}}"#, old_roots.home);
    std::fs::write(&outside, &original).unwrap();
    std::os::unix::fs::symlink(&outside, new_paths.config.join("link.json")).unwrap();

    let (report, _) = relocate_in(&new_paths, &new_roots, None, cfg!(windows), |p| p.exists());
    assert_eq!(report.rewritten_files, 0);
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), original);
}
