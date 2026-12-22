use super::*;

#[test]
fn finds_drive_c_in_wine_proton_and_umu_prefixes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Wine and CrossOver: drive_c in the prefix itself.
    let wine = root.join("Wine");
    std::fs::create_dir_all(wine.join("drive_c")).unwrap();
    assert_eq!(wine_prefix_root(&wine), Some(wine.clone()));

    // Proton run directly: Irori's prefix is Proton's compat data
    // folder, and the Wine prefix with the saves is `pfx` inside it.
    let proton = root.join("Stalker 2");
    let saves = proton.join("pfx/drive_c/users/steamuser/AppData/Local/Stalker2/Saved/SaveGames");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("SaveSlot_0.sav"), b"save").unwrap();
    assert_eq!(wine_prefix_root(&proton), Some(proton.join("pfx")));
    assert!(
        wine_prefix_root(&proton)
            .unwrap()
            .join("drive_c/users/steamuser/AppData/Local/Stalker2/Saved/SaveGames/SaveSlot_0.sav")
            .is_file()
    );

    // umu: flat prefix, with a `pfx` link back to itself.
    let umu = root.join("umu");
    std::fs::create_dir_all(umu.join("drive_c")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(".", umu.join("pfx")).unwrap();
    assert_eq!(wine_prefix_root(&umu), Some(umu.clone()));

    // Not created yet.
    assert_eq!(wine_prefix_root(&root.join("New game")), None);
}

#[test]
fn looks_games_up_by_store_id_then_title() {
    let game = |runner, app: &str| GameInfo {
        runner: Some(runner),
        app_name: app.into(),
        title: "Hades".into(),
        ..Default::default()
    };
    let steam = query_for(&game(Runner::Steam, "1145360"));
    assert_eq!((steam.steam_id, steam.gog_id), (Some(1145360), None));
    let gog = query_for(&game(Runner::Gog, "1207658691"));
    assert_eq!((gog.steam_id, gog.gog_id), (None, Some(1207658691)));
    let epic = query_for(&game(Runner::Legendary, "Min"));
    assert_eq!((epic.steam_id, epic.gog_id), (None, None));
    assert_eq!(epic.names, ["Hades"]);
    assert!(epic.normalized && !epic.fuzzy && !epic.multiple);
}
