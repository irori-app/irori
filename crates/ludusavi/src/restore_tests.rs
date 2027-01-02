use super::*;

fn files(paths: &[&str]) -> Vec<(String, u64)> {
    paths.iter().map(|p| (p.to_string(), 10)).collect()
}

#[test]
fn moves_the_saves_of_the_main_prefix_into_the_current_one() {
    let backup = files(&[
        "/old/Stalker 2/pfx/drive_c/users/steamuser/AppData/Local/Stalker2/a.sav",
        "/old/Stalker 2/pfx/drive_c/users/steamuser/AppData/Local/Stalker2/b.sav",
        "/old/Stalker 2/pfx/user.reg",
        "/ancient/pfx/drive_c/users/steamuser/AppData/Local/Stalker2/a.sav",
        "/home/me/.config/stalker/settings.ini",
    ]);
    let p = plan(
        &backup,
        Some(Path::new("/games/Stalker 2/pfx")),
        Some("steamuser"),
        false,
        false,
    );
    assert_eq!(p.moved_from.as_deref(), Some("/old/Stalker 2/pfx"));
    assert_eq!(p.moved_into.as_deref(), Some("/games/Stalker 2/pfx"));
    assert_eq!(p.redirect_kind, Some(RedirectKind::WinePrefix));
    let targets: Vec<(&str, FileKind, bool)> = p
        .files
        .iter()
        .map(|f| (f.target.as_str(), f.kind, f.included))
        .collect();
    assert_eq!(
        targets,
        [
            (
                "/games/Stalker 2/pfx/drive_c/users/steamuser/AppData/Local/Stalker2/a.sav",
                FileKind::Save,
                true
            ),
            (
                "/games/Stalker 2/pfx/drive_c/users/steamuser/AppData/Local/Stalker2/b.sav",
                FileKind::Save,
                true
            ),
            ("/games/Stalker 2/pfx/user.reg", FileKind::Registry, false),
            (
                "/ancient/pfx/drive_c/users/steamuser/AppData/Local/Stalker2/a.sav",
                FileKind::OtherPrefix,
                false
            ),
            (
                "/home/me/.config/stalker/settings.ini",
                FileKind::Save,
                true
            ),
        ]
    );
    assert_eq!(p.left_out(FileKind::Registry), 1);
    assert_eq!(p.left_out(FileKind::OtherPrefix), 1);
    // Asked for, the registry comes along.
    let p = plan(
        &backup,
        Some(Path::new("/games/Stalker 2/pfx")),
        Some("steamuser"),
        false,
        true,
    );
    assert_eq!(p.left_out(FileKind::Registry), 0);
    let off = p.toggled_off();
    assert!(off.contains("/ancient/pfx/drive_c/users/steamuser/AppData/Local/Stalker2/a.sav"));
}

#[test]
fn renames_the_wine_user_and_places_windows_paths() {
    let p = plan(
        &files(&["/p/drive_c/users/alice/Saved Games/x.sav"]),
        Some(Path::new("/p")),
        Some("bob"),
        false,
        false,
    );
    assert_eq!(p.files[0].target, "/p/drive_c/users/bob/Saved Games/x.sav");
    assert_eq!(p.moved_from, None);

    // Made on Windows.
    let backup = files(&[
        "C:/Users/Alice/AppData/Roaming/Game/save.dat",
        "C:/ProgramData/Game/global.dat",
    ]);
    let p = plan(
        &backup,
        Some(Path::new("/q/pfx")),
        Some("steamuser"),
        false,
        false,
    );
    assert_eq!(p.redirect_kind, Some(RedirectKind::WindowsToWine));
    assert_eq!(
        p.files[0].target,
        "/q/pfx/drive_c/users/steamuser/AppData/Roaming/Game/save.dat"
    );
    assert_eq!(
        p.files[1].target,
        "/q/pfx/drive_c/ProgramData/Game/global.dat"
    );
    assert!(p.files.iter().all(|f| f.included));
    // A native game has no place for them.
    let p = plan(&backup, None, None, false, false);
    assert_eq!(p.left_out(FileKind::NoPlace), 2);
    // On Windows with no user remap they are already in place.
    let p = plan(&backup, None, None, true, false);
    assert!(p.redirects.is_empty() && p.files.iter().all(|f| f.included));
}

#[test]
fn redirects_wine_prefix_saves_onto_windows_host() {
    let backup = files(&[
        "/home/deck/.local/share/irori/prefixes/Hades/drive_c/users/steamuser/Documents/Saved Games/Hades/Profile1.sav",
        "/home/deck/.local/share/irori/prefixes/Hades/drive_c/ProgramData/Hades/global.dat",
        "/home/deck/.local/share/irori/prefixes/Hades/user.reg",
        "/home/deck/.config/hades-native/local.ini",
    ]);
    let p = plan_with_context(
        &backup,
        RestoreContext {
            current_prefix: None,
            current_user: Some("Edward"),
            current_home: Some(Path::new("C:/Users/Edward")),
            origin_home: Some("/home/deck"),
            custom_save_folder: None,
            windows_host: true,
            registry: true,
        },
    );
    assert_eq!(p.redirect_kind, Some(RedirectKind::WineToWindows));
    assert_eq!(
        p.files[0].target,
        "C:/Users/Edward/Documents/Saved Games/Hades/Profile1.sav"
    );
    assert!(p.files[0].included);
    assert_eq!(p.files[1].target, "C:/ProgramData/Hades/global.dat");
    assert!(p.files[1].included);
    assert_eq!(p.files[2].kind, FileKind::Registry);
    assert!(
        !p.files[2].included,
        "Wine registry files must stay out on Windows"
    );
    assert_eq!(p.files[3].kind, FileKind::NoPlace);
    assert!(!p.files[3].included);
}

#[test]
fn redirects_windows_and_posix_user_folders_across_devices() {
    // Windows -> Windows (different user, preserving Public).
    let win_backup = files(&[
        "C:/Users/Alice/AppData/Roaming/Celeste/0.celeste",
        "C:/Users/Public/Documents/Celeste/shared.dat",
    ]);
    let p = plan_with_context(
        &win_backup,
        RestoreContext {
            current_user: Some("Bob"),
            windows_host: true,
            ..Default::default()
        },
    );
    assert_eq!(p.redirect_kind, Some(RedirectKind::UserFolder));
    assert_eq!(p.moved_from.as_deref(), Some("C:/Users/Alice"));
    assert_eq!(p.moved_into.as_deref(), Some("C:/Users/Bob"));
    assert_eq!(
        p.files[0].target,
        "C:/Users/Bob/AppData/Roaming/Celeste/0.celeste"
    );
    assert_eq!(
        p.files[1].target,
        "C:/Users/Public/Documents/Celeste/shared.dat"
    );

    // Linux -> Steam Deck native POSIX home remap.
    let linux_backup = files(&["/home/alice/.local/share/Celeste/Saves/0.celeste"]);
    let p = plan_with_context(
        &linux_backup,
        RestoreContext {
            current_home: Some(Path::new("/home/deck")),
            origin_home: Some("/home/alice"),
            windows_host: false,
            ..Default::default()
        },
    );
    assert_eq!(p.redirect_kind, Some(RedirectKind::UserFolder));
    assert_eq!(p.moved_from.as_deref(), Some("/home/alice"));
    assert_eq!(p.moved_into.as_deref(), Some("/home/deck"));
    assert_eq!(
        p.files[0].target,
        "/home/deck/.local/share/Celeste/Saves/0.celeste"
    );
}

#[test]
fn redirects_only_at_folder_boundaries() {
    let r = [Redirect {
        source: "/a/pfx".into(),
        target: "/b/pfx".into(),
    }];
    assert_eq!(redirect("/a/pfx/drive_c/x", &r), "/b/pfx/drive_c/x");
    assert_eq!(redirect("/a/pfx2/drive_c/x", &r), "/a/pfx2/drive_c/x");
}

#[test]
fn adds_redirects_and_toggles_to_a_copy_of_ludusavis_settings() {
    let p = plan(
        &files(&["/old/pfx/drive_c/users/u/a.sav", "/old/pfx/system.reg"]),
        Some(Path::new("/new/pfx")),
        Some("u"),
        false,
        false,
    );
    let own = "manifest:\n  url: https://example.invalid/m.yaml\nredirects:\n  - kind: bidirectional\n    source: /x\n    target: /y\nrestore:\n  path: /backups\n  sort:\n    key: name\n";
    let out = configure(own, "Game", &p).unwrap();
    let v: serde_yaml_ng::Value = serde_yaml_ng::from_str(&out).unwrap();
    let redirects = v["redirects"].as_sequence().unwrap();
    assert_eq!(
        redirects[0]["source"].as_str(),
        Some("/old/pfx/drive_c/users/u")
    );
    assert_eq!(redirects[0]["kind"].as_str(), Some("restore"));
    assert_eq!(redirects.last().unwrap()["source"].as_str(), Some("/x"));
    assert_eq!(v["restore"]["path"].as_str(), Some("/backups"));
    assert_eq!(
        v["manifest"]["url"].as_str(),
        Some("https://example.invalid/m.yaml")
    );
    assert_eq!(
        v["restore"]["toggledPaths"]["Game"]["/new/pfx/system.reg"].as_bool(),
        Some(false)
    );
    assert_eq!(
        v["restore"]["toggledPaths"]["Game"]["/old/pfx/system.reg"].as_bool(),
        Some(false)
    );
    // No settings yet.
    assert!(configure("", "Game", &p).unwrap().contains("redirects"));
}

#[test]
fn reads_the_backup_folder_from_ludusavis_settings() {
    let config = "manifest:\n  url: x\nbackup:\n  path: /games/ludusavi-backup\n";
    assert_eq!(
        backup_path(config),
        Some(std::path::PathBuf::from("/games/ludusavi-backup"))
    );
    assert_eq!(backup_path("backup: {}\n"), None);
    assert_eq!(backup_path("{not yaml"), None);
}

#[test]
fn finds_the_wine_user_of_a_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let users = dir.path().join("drive_c/users");
    std::fs::create_dir_all(users.join("Public")).unwrap();
    std::fs::create_dir_all(users.join("alice")).unwrap();
    assert_eq!(wine_user(dir.path()).as_deref(), Some("alice"));
    std::fs::create_dir_all(users.join("steamuser")).unwrap();
    assert_eq!(wine_user(dir.path()).as_deref(), Some("steamuser"));
    assert_eq!(wine_user(&dir.path().join("nothing")), None);
}

#[test]
fn redirects_cross_os_no_place_files_into_single_custom_save_folder() {
    // POSIX backup restored onto Windows host with 1 configured custom save folder.
    let posix_backup = files(&[
        "/home/alice/Games/FH2/Saves/slot1.sav",
        "/home/alice/Games/FH2/Saves/sub/profile.dat",
    ]);
    let p = plan_with_context(
        &posix_backup,
        RestoreContext {
            current_user: Some("Eduardo"),
            custom_save_folder: Some(Path::new(r"D:\Games\FH2 Azimuth\Saves")),
            windows_host: true,
            ..Default::default()
        },
    );
    assert_eq!(p.redirect_kind, Some(RedirectKind::UserFolder));
    assert_eq!(p.moved_from.as_deref(), Some("/home/alice/Games/FH2/Saves"));
    assert_eq!(p.moved_into.as_deref(), Some("D:/Games/FH2 Azimuth/Saves"));
    assert_eq!(p.left_out(FileKind::NoPlace), 0);
    assert_eq!(p.files[0].target, "D:/Games/FH2 Azimuth/Saves/slot1.sav");
    assert_eq!(
        p.files[1].target,
        "D:/Games/FH2 Azimuth/Saves/sub/profile.dat"
    );
    assert!(
        p.files
            .iter()
            .all(|f| f.included && f.kind == FileKind::Save)
    );

    // Windows backup restored onto native POSIX host (no Wine prefix) with 1 custom folder.
    let win_backup = files(&["D:/Games/FH2/Saves/slot1.sav"]);
    let p2 = plan_with_context(
        &win_backup,
        RestoreContext {
            current_home: Some(Path::new("/home/deck")),
            custom_save_folder: Some(Path::new("/home/deck/Saves/FH2")),
            windows_host: false,
            ..Default::default()
        },
    );
    assert_eq!(p2.redirect_kind, Some(RedirectKind::UserFolder));
    assert_eq!(p2.left_out(FileKind::NoPlace), 0);
    assert_eq!(p2.files[0].target, "/home/deck/Saves/FH2/slot1.sav");
    assert!(p2.files[0].included);
}

#[test]
fn refuses_unsafe_no_place_redirects_on_root_collapse_or_traversal() {
    // Disjoint POSIX roots collapse to `/` -> must stay NoPlace.
    let disjoint = files(&["/opt/game/a.sav", "/var/game/b.sav"]);
    let p = plan_with_context(
        &disjoint,
        RestoreContext {
            custom_save_folder: Some(Path::new(r"D:\Saves\Game")),
            windows_host: true,
            ..Default::default()
        },
    );
    assert_eq!(p.left_out(FileKind::NoPlace), 2);
    assert!(p.redirects.is_empty());

    // Traversal `..` segment -> must stay NoPlace.
    let traversal = files(&["/home/alice/Saves/../evil.sav"]);
    let p2 = plan_with_context(
        &traversal,
        RestoreContext {
            custom_save_folder: Some(Path::new(r"D:\Saves\Game")),
            windows_host: true,
            ..Default::default()
        },
    );
    assert_eq!(p2.left_out(FileKind::NoPlace), 1);
    assert!(p2.redirects.is_empty());

    // No custom folder (`None`, e.g. 0 or >1 configured) -> leaves NoPlace unchanged.
    let single = files(&["/home/alice/Saves/slot1.sav"]);
    let p3 = plan_with_context(
        &single,
        RestoreContext {
            custom_save_folder: None,
            windows_host: true,
            ..Default::default()
        },
    );
    assert_eq!(p3.left_out(FileKind::NoPlace), 1);
}
