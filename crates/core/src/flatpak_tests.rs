use super::*;

#[test]
fn validates_flatpak_app_ids() {
    assert!(is_valid_app_id("org.prismlauncher.PrismLauncher"));
    assert!(is_valid_app_id("org.DolphinEmu.dolphin-emu"));
    assert!(is_valid_app_id("net.sourceforge.m64py.M64Py"));
    assert!(!is_valid_app_id(""));
    assert!(!is_valid_app_id("--system"));
    assert!(!is_valid_app_id("no_dots"));
    assert!(!is_valid_app_id("org.bad id"));
}

#[test]
fn parses_and_deduplicates_flatpak_list_output() {
    let out = "\
org.prismlauncher.PrismLauncher\tPrism Launcher\t9.4\tflathub
org.prismlauncher.PrismLauncher\tPrism Launcher\t9.4\tflathub
com.hypixel.Hytale\t\t1.0\tlocal
not-an-id\tBroken\t1.0\tflathub
";
    let apps = parse_list_output(out);
    assert_eq!(apps.len(), 2);
    assert_eq!(apps[0].app_id, "org.prismlauncher.PrismLauncher");
    assert_eq!(apps[0].name, "Prism Launcher");
    assert_eq!(apps[0].version, "9.4");
    assert_eq!(apps[0].origin, "flathub");
    assert_eq!(apps[1].app_id, "com.hypixel.Hytale");
    assert_eq!(apps[1].name, "Hytale");
}

#[test]
fn enriches_icons_and_sorts_games_before_utilities() {
    let tmp = tempfile::tempdir().unwrap();
    let share = tmp.path().join("exports/share");
    std::fs::create_dir_all(share.join("applications")).unwrap();
    std::fs::create_dir_all(share.join("icons/hicolor/256x256/apps")).unwrap();
    std::fs::create_dir_all(share.join("icons/hicolor/64x64/apps")).unwrap();
    std::fs::write(
            share.join("applications/org.prismlauncher.PrismLauncher.desktop"),
            "[Desktop Entry]\nName=Prism Launcher\nIcon=org.prismlauncher.PrismLauncher\nCategories=Game;Utility;\n",
        )
        .unwrap();
    std::fs::write(
        share.join("applications/org.mozilla.firefox.desktop"),
        "[Desktop Entry]\nName=Firefox\nCategories=Network;WebBrowser;\n",
    )
    .unwrap();
    let high_res = share.join("icons/hicolor/256x256/apps/org.prismlauncher.PrismLauncher.png");
    let low_res = share.join("icons/hicolor/64x64/apps/org.prismlauncher.PrismLauncher.png");
    std::fs::write(&high_res, b"png").unwrap();
    std::fs::write(&low_res, b"png").unwrap();

    let mut apps = vec![
        InstalledFlatpak {
            app_id: "org.mozilla.firefox".into(),
            name: "Alpha Browser".into(),
            version: "136".into(),
            origin: "flathub".into(),
            icon_path: None,
            is_game: false,
        },
        InstalledFlatpak {
            app_id: "org.prismlauncher.PrismLauncher".into(),
            name: "Prism Launcher".into(),
            version: "9.4".into(),
            origin: "flathub".into(),
            icon_path: None,
            is_game: false,
        },
    ];
    enrich_and_sort(&mut apps, &[share]);
    assert_eq!(apps[0].app_id, "org.prismlauncher.PrismLauncher");
    assert!(apps[0].is_game);
    assert_eq!(apps[0].icon_path, Some(high_res));
    assert_eq!(apps[1].app_id, "org.mozilla.firefox");
    assert!(!apps[1].is_game);
}

#[test]
fn checks_local_installation_in_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("app");
    std::fs::create_dir_all(root.join("com.example.Game/current")).unwrap();
    assert!(is_app_installed_in(
        "com.example.Game",
        std::slice::from_ref(&root)
    ));
    assert!(!is_app_installed_in(
        "com.example.Other",
        std::slice::from_ref(&root)
    ));
    assert!(!is_app_installed_in("--bad", &[root]));
}

#[test]
fn apply_flatpak_run_env_forwards_all_env_when_requested() {
    let mut env = LaunchEnvironment::default();
    env.env.insert("FOO".into(), "bar".into());
    env.env.insert("MANGOHUD".into(), "1".into());
    env.env_remove.push("UNSET_ME".into());
    env.wrappers = vec![vec!["mangohud".into()], vec!["gamemoderun".into()]];
    let mut spec = CommandSpec::new("flatpak").args([
        "run",
        "org.prismlauncher.PrismLauncher",
        "--launch",
        "Survival",
    ]);
    let wrappers = apply_flatpak_run_env(&mut spec, &env, true);
    assert_eq!(wrappers, vec![vec!["gamemoderun"]]);
    let args: Vec<String> = spec
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let app_idx = args
        .iter()
        .position(|a| a == "org.prismlauncher.PrismLauncher")
        .unwrap();
    let foo_idx = args.iter().position(|a| a == "--env=FOO=bar").unwrap();
    let unset_idx = args
        .iter()
        .position(|a| a == "--unset-env=UNSET_ME")
        .unwrap();
    assert!(foo_idx < app_idx);
    assert!(unset_idx < app_idx);
    assert_eq!(args[app_idx + 1], "--launch");
    assert_eq!(args[app_idx + 2], "Survival");
}

#[test]
fn parses_custom_flatpak_installation_configs() {
    let conf = "\
# Comment
[Installation \"sdcard\"]
Path=/run/media/deck/SD/flatpak
DisplayName=SD Card

[OtherSection]
Path=/ignored/path

[Installation \"extra\"]
Path=/mnt/games/flatpak
";
    assert_eq!(
        parse_installation_conf(conf),
        vec![
            PathBuf::from("/run/media/deck/SD/flatpak"),
            PathBuf::from("/mnt/games/flatpak"),
        ]
    );
}

#[test]
fn resolves_scalable_svg_icon_when_no_png_exists() {
    let tmp = tempfile::tempdir().unwrap();
    let share = tmp.path().join("exports/share");
    std::fs::create_dir_all(share.join("icons/hicolor/scalable/apps")).unwrap();
    let svg = share.join("icons/hicolor/scalable/apps/org.flatpak.Builder.svg");
    std::fs::write(&svg, "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>").unwrap();

    let found = resolve_exported_icon("org.flatpak.Builder", std::slice::from_ref(&share));
    assert_eq!(found, Some(svg));
}

#[test]
fn resolve_cwd_prefers_custom_override_over_default() {
    let custom = resolve_cwd("org.flatpak.Builder", " /tmp/custom-cwd ");
    assert_eq!(custom, Some(PathBuf::from("/tmp/custom-cwd")));
    let fallback = resolve_cwd("org.example.NonExistentAppId", "");
    assert_eq!(fallback, dirs::home_dir());
}
