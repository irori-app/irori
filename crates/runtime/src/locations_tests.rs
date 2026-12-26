// CrossOver is a macOS program, with Unix paths.
#[cfg(unix)]
#[test]
fn reads_crossovers_own_bottles_folder() {
    use super::*;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let prefs = home.join("CrossOver.plist");
    let write = |value: &str| {
        let mut d = plist::Dictionary::new();
        d.insert("BottleDir".into(), plist::Value::String(value.into()));
        d.insert("Other".into(), plist::Value::Boolean(true));
        plist::Value::Dictionary(d).to_file_binary(&prefs).unwrap();
    };
    write("/Volumes/Games/Bottles/");
    assert_eq!(
        crossover_preferred_bottles(&prefs, home),
        Some(PathBuf::from("/Volumes/Games/Bottles"))
    );
    write("~/Games/CrossOver");
    assert_eq!(
        crossover_preferred_bottles(&prefs, home),
        Some(home.join("Games/CrossOver"))
    );
    // Unset, relative or another user's `~name` are not a folder to use.
    for value in ["", "Bottles", "~other/Bottles"] {
        write(value);
        assert_eq!(crossover_preferred_bottles(&prefs, home), None, "{value}");
    }
    assert_eq!(
        crossover_preferred_bottles(&home.join("missing.plist"), home),
        None
    );
}

#[test]
fn finds_steam_installed_as_a_snap() {
    let home = tempfile::tempdir().unwrap();
    let snap = home.path().join("snap/steam/common/.local/share/Steam");
    std::fs::create_dir_all(snap.join("steamapps")).unwrap();
    let found = irori_core::platform::find_linux_steam(home.path(), "steamapps");
    assert_eq!(found, Some(snap));
}

#[test]
fn a_flatpak_steam_wins_over_an_empty_native_folder() {
    let home = tempfile::tempdir().unwrap();
    let native = home.path().join(".steam/steam");
    std::fs::create_dir_all(native.join("steamapps")).unwrap();
    let flatpak = home
        .path()
        .join(".var/app/com.valvesoftware.Steam/.local/share/Steam");
    std::fs::create_dir_all(flatpak.join("steamapps")).unwrap();
    std::fs::write(flatpak.join("steamapps/libraryfolders.vdf"), "").unwrap();
    let found = irori_core::platform::find_linux_steam(home.path(), "steamapps");
    assert_eq!(found, Some(flatpak));
}

#[test]
fn reads_whisky_bottle_name_from_metadata_plist() {
    use super::*;
    let dir = tempfile::tempdir().unwrap();
    let plist_path = dir.path().join("Metadata.plist");

    let mut info = plist::Dictionary::new();
    info.insert("name".into(), plist::Value::String("Steam Gaming".into()));
    let mut root = plist::Dictionary::new();
    root.insert("info".into(), plist::Value::Dictionary(info));
    plist::Value::Dictionary(root)
        .to_file_xml(&plist_path)
        .unwrap();
    assert_eq!(
        whisky_bottle_name(&plist_path).as_deref(),
        Some("Steam Gaming")
    );

    let mut flat = plist::Dictionary::new();
    flat.insert(
        "name".into(),
        plist::Value::String("  Windows Steam  ".into()),
    );
    plist::Value::Dictionary(flat)
        .to_file_binary(&plist_path)
        .unwrap();
    assert_eq!(
        whisky_bottle_name(&plist_path).as_deref(),
        Some("Windows Steam")
    );

    assert_eq!(whisky_bottle_name(&dir.path().join("missing.plist")), None);
}
