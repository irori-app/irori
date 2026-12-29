use super::*;

fn drive(mount: &str, total: u64, free: u64) -> Drive {
    Drive {
        name: String::new(),
        mount: mount.into(),
        total,
        free,
    }
}

fn game(app: &str, path: &str, bytes: u64) -> Located {
    Located {
        holding: Holding::Game,
        path: path.into(),
        bytes,
        game: Some((GameId::new(Runner::Gog, app), app.to_uppercase())),
    }
}

fn other(holding: Holding, path: &str, bytes: u64) -> Located {
    Located {
        holding,
        path: path.into(),
        bytes,
        game: None,
    }
}

#[test]
fn sizes_add_up_per_disk_on_the_deepest_mount() {
    let drives = [drive("/", 1000, 300), drive("/mnt/games", 5000, 1000)];
    let located = [
        game("a", "/home/u/Games/A", 100),
        game("b", "/mnt/games/B", 900),
        game("c", "/mnt/games/C", 2000),
        other(Holding::Prefix, "/mnt/games/Prefixes/C", 50),
        other(
            Holding::WineBuild,
            "/home/u/.local/share/irori/tools/wine/x",
            30,
        ),
        other(Holding::IroriData, "/home/u/.cache/irori", 20),
        // On no known disk: left out.
        other(Holding::Emulators, "relative/engines", 7),
    ];
    let disks = aggregate(&located, &drives);
    assert_eq!(disks.len(), 2);
    let games = &disks[0];
    assert_eq!(games.drive.mount, Path::new("/mnt/games"));
    assert_eq!(games.games_bytes(), 2900);
    assert_eq!(games.games[0].title, "C");
    assert_eq!(games.support[&Holding::Prefix], 50);
    assert_eq!(games.other_bytes(), 4000 - 2950);
    let root = &disks[1];
    assert_eq!(root.games_bytes(), 100);
    assert_eq!(root.support_bytes(), 50);
    assert_eq!(root.other_bytes(), 700 - 150);
}

#[test]
fn mounts_of_one_volume_are_one_disk() {
    let subvolume = |mount: &str| Drive {
        name: "/dev/nvme0n1p3".into(),
        ..drive(mount, 1000, 100)
    };
    let drives = [
        subvolume("/"),
        subvolume("/home"),
        drive("/mnt/usb", 1000, 100),
    ];
    let located = [
        game("a", "/home/u/Games/A", 300),
        other(Holding::IroriData, "/var/cache/irori", 20),
        game("b", "/mnt/usb/B", 50),
    ];
    let disks = aggregate(&located, &drives);
    assert_eq!(disks.len(), 2);
    assert_eq!(disks[0].drive.mount, Path::new("/"));
    assert_eq!(disks[0].games_bytes(), 300);
    assert_eq!(disks[0].support_bytes(), 20);
    assert_eq!(disks[0].other_bytes(), 900 - 320);
    // Same size and free space but no device name to match: kept apart.
    assert_eq!(disks[1].drive.mount, Path::new("/mnt/usb"));

    // Free space read a moment apart still matches by device.
    let busy = Drive {
        free: 90,
        ..subvolume("/home")
    };
    assert!(subvolume("/").same_volume(&busy));
    let tmpfs = |mount: &str, free| Drive {
        name: "tmpfs".into(),
        ..drive(mount, 1000, free)
    };
    assert!(!tmpfs("/tmp", 900).same_volume(&tmpfs("/dev/shm", 1000)));
}

#[test]
fn a_game_inside_a_prefix_counts_once() {
    let drives = [drive("/", 10_000, 0)];
    let located = [
        other(Holding::Prefix, "/p/Battle.net", 5000),
        game("d", "/p/Battle.net/drive_c/Games/Diablo", 4000),
        game("d2", "/p/Battle.net/drive_c/Games/Diablo", 4000),
    ];
    let disks = aggregate(&located, &drives);
    assert_eq!(disks[0].games_bytes(), 4000);
    assert_eq!(disks[0].support[&Holding::Prefix], 1000);
    // More used than measured never goes negative.
    assert_eq!(disks[0].other_bytes(), 10_000 - 5000);
}

#[test]
fn prefixes_nothing_uses_are_orphans() {
    let candidates: Vec<PathBuf> = ["/p/Hades", "/p/Battle.net", "/p/Old", "/p/Shared"]
        .map(PathBuf::from)
        .to_vec();
    let used = [
        PathBuf::from("/p/Hades"),
        // A launcher's game installed inside its prefix.
        PathBuf::from("/p/Battle.net/drive_c/Program Files/Diablo"),
        // A game's custom prefix outside the folder doesn't save anything here.
        PathBuf::from("/elsewhere/Shared"),
    ];
    let orphans = orphan_prefixes(&candidates, &used);
    assert_eq!(orphans, [&candidates[2], &candidates[3]]);
}

fn release(kind: &str, version: &str, date: &str, dir: &str) -> Release {
    Release {
        version: version.into(),
        kind: kind.into(),
        date: date.into(),
        install_dir: Some(dir.into()),
        is_installed: Some(true),
        ..Release::default()
    }
}

#[test]
fn only_old_builds_nothing_uses_go() {
    let releases = [
        release(
            "GE-Proton",
            "GE-Proton9-1",
            "2024-01-01",
            "/t/proton/GE-Proton9-1",
        ),
        release(
            "GE-Proton",
            "GE-Proton9-5",
            "2024-06-01",
            "/t/proton/GE-Proton9-5",
        ),
        release(
            "GE-Proton",
            "GE-Proton10-1",
            "2025-02-01",
            "/t/proton/GE-Proton10-1",
        ),
        release("Wine-GE", "wine-ge-8", "2023-01-01", "/t/wine/wine-ge-8"),
    ];
    let used = [PathBuf::from("/t/proton/GE-Proton9-5/proton")];
    let unused: Vec<&str> = unused_builds(&releases, &used)
        .into_iter()
        .map(|r| r.version.as_str())
        .collect();
    // 9-5 is used, 10-1 is the newest Proton, wine-ge-8 the only Wine.
    assert_eq!(unused, ["GE-Proton9-1"]);
}

#[test]
fn steam_keeps_leftovers_only_of_apps_it_no_longer_has() {
    let tmp = tempfile::tempdir().unwrap();
    let (main, other) = (tmp.path().join("Steam"), tmp.path().join("Library"));
    for dir in [
        "Steam/steamapps/compatdata/620/pfx",
        "Steam/steamapps/compatdata/440/pfx",
        "Steam/steamapps/compatdata/0/pfx",
        // A non-Steam shortcut's prefix: no manifest by design.
        "Steam/steamapps/compatdata/3456789012/pfx",
        "Steam/steamapps/shadercache/440",
        "Library/steamapps/shadercache/570",
        "Library/steamapps/compatdata/not-an-app",
    ] {
        std::fs::create_dir_all(tmp.path().join(dir)).unwrap();
    }
    // 620 is installed in the other library; 570 in the main one.
    std::fs::write(other.join("steamapps/appmanifest_620.acf"), "").unwrap();
    std::fs::write(main.join("steamapps/appmanifest_570.acf"), "").unwrap();
    let found = steam_leftovers(&[main.clone(), other]);
    assert_eq!(
        found,
        [
            SteamLeftover {
                path: main.join("steamapps/compatdata/440"),
                app: 440,
                prefix: true,
            },
            SteamLeftover {
                path: main.join("steamapps/shadercache/440"),
                app: 440,
                prefix: false,
            },
        ]
    );
}

#[test]
fn stray_folders_are_what_nothing_uses() {
    let candidates: Vec<PathBuf> = [
        "/g/Hades",
        "/g/Old game",
        "/g/ROMs",
        "/g/Heroic",
        "/g/.cache",
        "/g/Mods",
    ]
    .map(PathBuf::from)
    .to_vec();
    let used = [
        PathBuf::from("/g/Hades"),
        // A folder the settings name (ROMs), one that holds a game.
        PathBuf::from("/g/ROMs"),
        PathBuf::from("/g/Heroic/Celeste"),
        // A setting naming a folder inside one keeps it too.
        PathBuf::from("/g/Mods/backups"),
    ];
    assert_eq!(stray_folders(&candidates, &used), [&candidates[1]]);
}

#[test]
fn only_what_may_hold_saves_goes_to_the_trash() {
    let item = |note| CleanupItem {
        path: "/x".into(),
        bytes: 1,
        note,
    };
    assert!(item(ItemNote::None).goes_to_trash(CleanupKind::OrphanPrefixes));
    assert!(item(ItemNote::None).goes_to_trash(CleanupKind::StrayFolders));
    assert!(item(ItemNote::SteamPrefix(440, None)).goes_to_trash(CleanupKind::SteamLeftovers));
    assert!(!item(ItemNote::SteamShaders(440, None)).goes_to_trash(CleanupKind::SteamLeftovers));
    assert!(!item(ItemNote::DriverShaders).goes_to_trash(CleanupKind::ShaderCaches));
    assert!(!item(ItemNote::LogFiles(3)).goes_to_trash(CleanupKind::Logs));
    assert!(!item(ItemNote::ArtThumbnails).goes_to_trash(CleanupKind::ArtCache));
    assert!(!item(ItemNote::ArtOriginals).goes_to_trash(CleanupKind::ArtCache));
    assert!(!item(ItemNote::StoreCatalogs).goes_to_trash(CleanupKind::ArtCache));
    assert!(!item(ItemNote::ArtThumbnails).reloads_library(CleanupKind::ArtCache));
    assert!(item(ItemNote::ArtOriginals).reloads_library(CleanupKind::ArtCache));
    assert!(item(ItemNote::StoreCatalogs).reloads_library(CleanupKind::ArtCache));
    assert!(is_shader_cache("Game.dxvk-cache"));
    assert!(is_shader_cache("vkd3d-proton.cache.write"));
    assert!(!is_shader_cache("cache.bin"));
}

#[test]
fn remove_dir_except_preserves_launcher_installers_only() {
    let tmp = tempfile::tempdir().unwrap();
    let stores = tmp.path().join("stores");
    let installers = stores.join("launchers/installers");
    std::fs::create_dir_all(&installers).unwrap();
    std::fs::create_dir_all(stores.join("epic")).unwrap();
    std::fs::write(stores.join("epic/catalog.json"), b"{}").unwrap();
    std::fs::write(stores.join("launchers/state.json"), b"{}").unwrap();
    std::fs::write(installers.join("setup.exe"), b"bin").unwrap();

    remove_dir_except(&stores, &installers).unwrap();
    assert!(!stores.join("epic").exists());
    assert!(!stores.join("launchers/state.json").exists());
    assert!(installers.join("setup.exe").is_file());

    // When the spared folder no longer exists, the whole directory goes.
    irori_core::fs_guard::remove_dir_all(&installers).unwrap();
    remove_dir_except(&stores, &installers).unwrap();
    assert!(!stores.exists());
}

#[test]
fn a_cleanup_deletes_only_what_the_report_offers() {
    let item = |path: &str| CleanupItem {
        path: path.into(),
        bytes: 10,
        note: ItemNote::None,
    };
    let report = StorageReport {
        disks: Vec::new(),
        cleanups: vec![
            Cleanup {
                kind: CleanupKind::OrphanPrefixes,
                items: vec![item("/p/Old"), item("/p/Older")],
            },
            Cleanup {
                kind: CleanupKind::Logs,
                items: vec![item("/logs")],
            },
        ],
    };
    let chosen = [
        PathBuf::from("/p/Older"),
        PathBuf::from("/home/u"),
        PathBuf::from("/logs"),
    ];
    let picked = select(&report, CleanupKind::OrphanPrefixes, &chosen);
    assert_eq!(picked, [item("/p/Older")]);
    assert!(select(&report, CleanupKind::ArtCache, &chosen).is_empty());
}

#[test]
fn measuring_counts_files_finds_parts_and_reuses_the_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join("Game");
    std::fs::create_dir_all(game.join("data")).unwrap();
    std::fs::write(game.join("game.exe"), [0u8; 100]).unwrap();
    std::fs::write(game.join("data/pak.bin.irori-part"), [0u8; 40]).unwrap();
    let file = tmp.path().join("storage.json");
    let mut measurer = Measurer::open(file.clone(), false);
    let size = measurer.measure(&game).unwrap();
    assert_eq!(size.bytes, 140);
    assert_eq!(
        size.parts,
        [(game.join("data/pak.bin.irori-part"), 40)].to_vec()
    );
    measurer.save();
    // An entry measured by an older Irori is walked again for what it
    // didn't record.
    std::fs::write(game.join("Game.dxvk-cache"), [0u8; 5]).unwrap();
    let mut old = Measurer::open(file.clone(), false);
    old.cache.folders.get_mut(&game).unwrap().version = 0;
    let size = old.measure(&game).unwrap();
    assert_eq!(size.shaders, [(game.join("Game.dxvk-cache"), 5)].to_vec());
    std::fs::remove_file(game.join("Game.dxvk-cache")).unwrap();
    measurer.cache.folders.get_mut(&game).unwrap().measured = 0;
    measurer.measure(&game).unwrap();
    measurer.save();

    // A change deep inside goes unseen until a rescan...
    std::fs::write(game.join("data/more.bin"), [0u8; 60]).unwrap();
    let mut cached = Measurer::open(file.clone(), false);
    assert_eq!(cached.measure(&game).unwrap().bytes, 140);
    let mut rescan = Measurer::open(file, true);
    assert_eq!(rescan.measure(&game).unwrap().bytes, 200);
    // ...while a file is always measured as it is.
    assert_eq!(rescan.measure(&game.join("game.exe")).unwrap().bytes, 100);
    assert!(rescan.measure(&tmp.path().join("missing")).is_none());
}

#[cfg(unix)]
#[test]
fn launcher_state_names_its_prefixes() {
    let state = serde_json::json!({
        "setups": {"battlenet": {"prefix": "/p/Battle.net", "wine": {"bin": "/t/wine/x/bin/wine"}}},
        "note": "not a path",
    });
    let mut out = Vec::new();
    paths_in_json(&state, &mut out);
    out.sort();
    assert_eq!(
        out,
        [PathBuf::from("/p/Battle.net"), "/t/wine/x/bin/wine".into()]
    );
}
