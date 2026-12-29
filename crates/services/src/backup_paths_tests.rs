use super::*;

fn linux(home: &str) -> BackupOrigin {
    BackupOrigin {
        os: "linux".into(),
        home: home.into(),
        config: format!("{home}/.config/irori"),
        data: format!("{home}/.local/share/irori"),
        cache: format!("{home}/.cache/irori"),
        flatpak: false,
    }
}

#[test]
fn another_user_and_flatpak_roots_move() {
    let flatpak = BackupOrigin {
        os: "linux".into(),
        home: "/home/ana".into(),
        config: "/home/ana/.var/app/io.irori.Irori/config/irori".into(),
        data: "/home/ana/.var/app/io.irori.Irori/data/irori".into(),
        cache: "/home/ana/.var/app/io.irori.Irori/cache/irori".into(),
        flatpak: true,
    };
    let here = linux("/home/bo");
    let remaps = automatic_remaps(&flatpak, &here);
    assert_eq!(
        remap_path(
            "/home/ana/.var/app/io.irori.Irori/data/irori/prefixes/Hades",
            &remaps,
            false
        ),
        "/home/bo/.local/share/irori/prefixes/Hades"
    );
    assert_eq!(
        remap_path("/home/ana/Games/Irori/Hades", &remaps, false),
        "/home/bo/Games/Irori/Hades"
    );
    assert_eq!(remap_path("/home/ana", &remaps, false), "/home/bo");
    // A folder that only starts with the same letters isn't inside.
    assert_eq!(
        remap_path("/home/anabel/x", &remaps, false),
        "/home/anabel/x"
    );
    assert_eq!(remap_path("/mnt/games/x", &remaps, false), "/mnt/games/x");
    // The same computer moves nothing.
    assert!(automatic_remaps(&here, &here).is_empty());
}

#[test]
fn windows_paths_move_without_case_and_with_its_separators() {
    let windows = BackupOrigin {
        os: "windows".into(),
        home: r"C:\Users\Ana".into(),
        config: r"C:\Users\Ana\AppData\Roaming\irori".into(),
        data: r"C:\Users\Ana\AppData\Local\irori".into(),
        cache: r"C:\Users\Ana\AppData\Local\irori\cache".into(),
        flatpak: false,
    };
    let here = BackupOrigin {
        os: "windows".into(),
        home: r"D:\Users\bo".into(),
        config: r"D:\Users\bo\AppData\Roaming\irori".into(),
        data: r"D:\Users\bo\AppData\Local\irori".into(),
        cache: r"D:\Users\bo\AppData\Local\irori\cache".into(),
        flatpak: false,
    };
    let remaps = automatic_remaps(&windows, &here);
    assert_eq!(
        remap_path(r"c:\users\ana\Games\Hades", &remaps, true),
        r"D:\Users\bo\Games\Hades"
    );
    assert_eq!(
        remap_path(r"C:\Users\Ana\AppData\Local\irori\cache\art", &remaps, true),
        r"D:\Users\bo\AppData\Local\irori\cache\art",
        "the most specific root wins"
    );
}

#[test]
fn a_backup_from_windows_restored_on_linux() {
    let origin = BackupOrigin {
        os: "windows".into(),
        home: r"C:\Users\Ana".into(),
        ..Default::default()
    };
    let remaps = automatic_remaps(&origin, &linux("/home/ana"));
    let mut settings = serde_json::json!({
        "defaultInstallPath": r"C:\Users\Ana\Games\Irori",
        "defaultSteamPath": r"C:\Program Files (x86)\Steam",
        "iroriRomFolders": [r"C:\Users\Ana\ROMs", r"E:\ROMs", "/srv/roms"],
        "launcherArgs": "-windowed",
        "wineVersion": {"bin": r"C:\wine\bin\wine.exe", "name": "Wine"},
    });
    remap_value(&mut settings, &remaps, false);
    assert_eq!(settings["defaultInstallPath"], "/home/ana/Games/Irori");
    let map = settings.as_object_mut().unwrap();
    let dropped = drop_foreign(map, false, false);
    assert_eq!(
        dropped,
        ["defaultSteamPath", "wineVersion", "iroriRomFolders"]
    );
    assert_eq!(
        settings["iroriRomFolders"],
        serde_json::json!(["/home/ana/ROMs", "/srv/roms"])
    );
    assert_eq!(settings["launcherArgs"], "-windowed");
}

#[test]
fn foreign_paths() {
    assert!(foreign_path("/home/ana/x", true));
    assert!(!foreign_path(r"C:\Games", true));
    assert!(foreign_path(r"C:\Games", false));
    assert!(foreign_path("D:/Games", false));
    assert!(foreign_path(r"\\nas\games", false));
    assert!(!foreign_path("/home/ana", false));
    assert!(!foreign_path("C:", false), "not a path");
    assert!(!foreign_path("", false));
}
