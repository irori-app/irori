use super::*;

fn touch(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"").unwrap();
}

#[test]
fn mac_bundle_runtime_layouts() {
    for layout in [
        "Contents/Resources/wine",
        "Wine.app/Contents/Resources/wine",
        "Contents/Resources",
        "wswine.bundle",
        "",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(layout);
        touch(&root.join("bin/wine64"));
        touch(&root.join("bin/wineserver"));
        let installation = wine_build(dir.path(), "macOS Wine");
        assert_eq!(Path::new(&installation.bin), root.join("bin/wine64"));
        assert!(is_valid(&installation));
    }
}

#[test]
fn finds_sikarugir_kegworks_and_wineskin_wrappers() {
    let root = tempfile::tempdir().unwrap();
    let apps = root.path().join("Applications");
    let new = apps.join("Sikarugir/Witcher.app/Contents/SharedSupport/wine/bin");
    touch(&new.join("wine"));
    touch(&new.join("wineserver"));
    let keg = apps.join("Kegworks/Hades.app/Contents/SharedSupport/wine/bin");
    touch(&keg.join("wine64"));
    touch(&keg.join("wine"));
    let old = apps.join("Wineskin/Old.app/Contents/Frameworks/wswine.bundle/bin");
    touch(&old.join("wine"));
    // Not an app, and an app without an engine.
    touch(&apps.join("Wineskin/notes.txt"));
    std::fs::create_dir_all(apps.join("Sikarugir/Empty.app/Contents")).unwrap();

    let found = wrapper_builds(std::slice::from_ref(&apps));
    let names: Vec<_> = found.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(
        names,
        ["Witcher (Sikarugir)", "Hades (Kegworks)", "Old (Wineskin)"]
    );
    assert_eq!(found[0].0, new.join("wine"));
    assert_eq!(found[1].0, keg.join("wine64"));
    assert_eq!(found[2].0, old.join("wine"));
}

#[test]
fn builds_sharing_a_name_carry_their_source() {
    let build = |name: &str, bin: &str, source| DiscoveredWine {
        installation: WineInstallation {
            bin: bin.into(),
            name: name.into(),
            kind: WineKind::Proton,
            ..Default::default()
        },
        source,
    };
    let labelled = sources_where_shared(vec![
        build("GE-Proton10-2", "/irori/proton", WineSource::Irori),
        build("GE-Proton10-2", "/steam/proton", WineSource::Steam),
        build("Proton 9.0", "/valve/proton", WineSource::Steam),
    ]);
    let sources: Vec<_> = labelled.iter().map(|(_, s)| *s).collect();
    assert_eq!(
        sources,
        [Some(WineSource::Irori), Some(WineSource::Steam), None]
    );
}

#[test]
fn natural_ordering() {
    let mut names = vec![
        "GE-Proton9-27",
        "GE-Proton10-2",
        "GE-Proton-latest",
        "GE-Proton9-3",
        "Proton-CachyOS-latest",
    ];
    names.sort_by(|a, b| version_cmp(b, a));
    assert_eq!(
        names,
        vec![
            "Proton-CachyOS-latest",
            "GE-Proton-latest",
            "GE-Proton10-2",
            "GE-Proton9-27",
            "GE-Proton9-3"
        ]
    );
}

#[test]
fn scans_dedupes_and_validates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    touch(&root.join("irori/proton/GE-Proton9-27/proton"));
    touch(&root.join("irori/proton/GE-Proton10-2/proton"));
    touch(&root.join("irori/proton/UMU-Latest/proton"));
    std::fs::create_dir_all(root.join("irori/proton/broken")).unwrap();
    touch(&root.join("irori/wine/wine-ge-8-26/bin/wine"));
    touch(&root.join("irori/wine/wine-ge-8-26/bin/wineserver"));
    std::fs::create_dir_all(root.join("irori/wine/wine-ge-8-26/lib64")).unwrap();
    touch(&root.join("irori/wine/no-server/bin/wine"));
    let steam = root.join("steam");
    touch(&steam.join("compatibilitytools.d/GE-Proton9-27/proton"));
    touch(&steam.join("steamapps/common/Proton 9.0/proton"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&steam, root.join("steam-link")).unwrap();
    touch(&root.join("lutris/runners/wine/lutris-7.2/bin/wine"));
    touch(&root.join("lutris/runners/wine/lutris-7.2/bin/wineserver"));
    touch(&root.join("bottles/soda-9/bin/wine"));
    touch(&root.join("bottles/soda-9/bin/wineserver"));
    touch(&root.join("bottles/ge-proton/proton"));
    let custom = root.join("custom/proton");
    touch(&custom);

    let mut roots = ScanRoots {
        irori_wine: vec![root.join("irori/wine")],
        irori_proton: vec![root.join("irori/proton")],
        steam_libraries: vec![steam.clone()],
        steam_compat_dirs: vec![root.join("steam-link/compatibilitytools.d")],
        lutris: vec![root.join("lutris")],
        bottles: vec![root.join("bottles")],
        custom: vec![
            custom.to_string_lossy().into_owned(),
            "/nonexistent/wine".into(),
        ],
        ..Default::default()
    };
    let list = finalize(scan(&roots));
    let names: Vec<(&str, WineSource)> = list
        .iter()
        .map(|w| (w.installation.name.as_str(), w.source))
        .collect();
    let custom_name = format!("Custom Proton - {}", custom.display());
    assert_eq!(
        names,
        vec![
            ("GE-Proton10-2", WineSource::Irori),
            ("GE-Proton9-27", WineSource::Irori),
            ("GE-Proton9-27", WineSource::Steam),
            ("ge-proton", WineSource::Bottles),
            (custom_name.as_str(), WineSource::Custom),
            ("wine-ge-8-26", WineSource::Irori),
            ("lutris-7.2", WineSource::Lutris),
            ("soda-9", WineSource::Bottles),
        ]
    );
    let ge = &list[5].installation;
    assert!(ge.lib.as_deref().unwrap().ends_with("lib64"));
    assert!(ge.lib32.is_none());
    assert!(Path::new(ge.wineserver.as_deref().unwrap()).ends_with("bin/wineserver"));

    roots.show_valve_proton = true;
    let list = finalize(scan(&roots));
    assert!(list.iter().any(|w| w.installation.name == "Proton 9.0"));
    let installs: Vec<WineInstallation> = list.into_iter().map(|w| w.installation).collect();
    assert_eq!(recommended(&installs).unwrap().name, "GE-Proton10-2");
}

/// Heroic #5988: builds Steam itself would find through
/// `STEAM_EXTRA_COMPAT_TOOLS_PATHS` (a folder of tools, or one tool).
// Steam's variable separates folders with ':', as on Linux.
#[cfg(unix)]
#[test]
fn extra_compat_tool_paths_are_scanned() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let home = root.join("home");
    touch(&root.join("nix/tools/GE-Proton10-1/proton"));
    touch(&root.join("nix/proton-cachyos/proton"));
    let extra = format!(
        "{}::{} ",
        root.join("nix/tools").display(),
        root.join("nix/proton-cachyos").display()
    );
    let dirs = steam_compat_dirs(&home.join(".steam/steam"), &home, Some(&extra));
    assert!(dirs.contains(&root.join("nix/tools")));
    assert!(dirs.contains(&root.join("nix/proton-cachyos")));
    assert!(dirs.contains(&home.join("snap/steam/common/.local/share/Steam/compatibilitytools.d")));
    assert_eq!(
        dirs.last(),
        Some(&PathBuf::from(
            "/usr/local/share/steam/compatibilitytools.d"
        ))
    );
    let roots = ScanRoots {
        steam_compat_dirs: dirs,
        ..Default::default()
    };
    let names: Vec<String> = finalize(scan(&roots))
        .into_iter()
        .map(|w| w.installation.name)
        .collect();
    assert!(names.contains(&"GE-Proton10-1".to_string()));
    assert!(names.contains(&"proton-cachyos".to_string()));
    assert!(steam_compat_dirs(Path::new("/s"), Path::new("/h"), None).len() >= 8);
}

/// Heroic #5953: Valve's Proton from a Flatpak Steam is offered while
/// the setting still names the native Steam's folder.
#[cfg(target_os = "linux")]
#[test]
fn every_steam_install_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let native = home.join(".steam/steam");
    std::fs::create_dir_all(native.join("steamapps")).unwrap();
    let flatpak = home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam");
    touch(&flatpak.join("steamapps/libraryfolders.vdf"));
    let installs = steam_installs(&native, home);
    assert_eq!(installs, vec![native.clone(), flatpak]);
    assert_eq!(steam_installs(&native, home).len(), 2, "listed once");
}

#[test]
fn recommendation_falls_back() {
    let wine = WineInstallation {
        name: "wine-11".into(),
        kind: WineKind::Wine,
        ..Default::default()
    };
    let valve = WineInstallation {
        name: "Proton 9.0".into(),
        kind: WineKind::Proton,
        ..Default::default()
    };
    assert_eq!(recommended(&[wine.clone(), valve.clone()]), Some(&valve));
    assert_eq!(recommended(std::slice::from_ref(&wine)), Some(&wine));
    assert_eq!(recommended(&[]), None);
}

#[test]
fn validation() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin/wine");
    touch(&bin);
    let mut w = WineInstallation {
        bin: format!("'{}'", bin.display()),
        kind: WineKind::Wine,
        ..Default::default()
    };
    assert!(!is_valid(&w), "wine without wineserver is invalid");
    touch(&dir.path().join("bin/wineserver"));
    w.wineserver = Some(
        dir.path()
            .join("bin/wineserver")
            .to_string_lossy()
            .into_owned(),
    );
    assert!(is_valid(&w));
    w.kind = WineKind::Proton;
    w.wineserver = None;
    assert!(is_valid(&w));
    assert!(!is_valid(&WineInstallation::default()));
}
