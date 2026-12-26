use super::super::shortcuts_file::NewShortcut;
use super::*;

fn wanted(id: &GameId, exe: &str, icon: Option<&str>) -> Map {
    NewShortcut {
        app_name: "Hades".into(),
        exe: format!("\"{exe}\""),
        start_dir: "\"/opt\"".into(),
        icon: icon.map(str::to_string),
        launch_options: format!("--launch \"{}/{}\" --wait", id.runner.id(), id.app_name),
        last_play_time: 0,
        tags: vec!["Irori".into()],
        irori_id: Some(format!("{}/{}", id.runner.id(), id.app_name)),
    }
    .to_entry()
}

fn foreign() -> Map {
    Map::new()
        .with("AppName", Value::String("Lutris game".into()))
        .with("Exe", Value::String("\"/usr/bin/lutris\"".into()))
        .with(
            "LaunchOptions",
            Value::String("lutris:rungameid/3 --launch \"gog/1\"".into()),
        )
}

#[test]
fn knows_its_entries_new_and_old() {
    let id = GameId::new(Runner::Gog, "1");
    assert_eq!(
        entry_game(ShortcutEntry(&wanted(&id, "/x/irori", None))),
        Some(id.clone())
    );
    // Written by an older Irori, without the tag.
    let old = Map::new()
        .with("Exe", Value::String("\"/usr/bin/irori\"".into()))
        .with("LaunchOptions", Value::String("--launch \"gog/1\"".into()));
    assert_eq!(entry_game(ShortcutEntry(&old)), Some(id.clone()));
    let flatpak = Map::new()
        .with("Exe", Value::String("\"flatpak\"".into()))
        .with(
            "LaunchOptions",
            Value::String("run app.irori.Irori --launch \"sideload/my app\" --wait".into()),
        );
    assert_eq!(
        entry_game(ShortcutEntry(&flatpak)),
        Some(GameId::new(Runner::Sideload, "my app"))
    );
    let link = Map::new()
        .with("Exe", Value::String("\"xdg-open\"".into()))
        .with(
            "LaunchOptions",
            Value::String("\"irori://launch/sideload/my%20app\"".into()),
        );
    assert_eq!(
        entry_game(ShortcutEntry(&link)),
        Some(GameId::new(Runner::Sideload, "my app"))
    );
    // Another program's entry, even one with a lookalike option.
    assert_eq!(entry_game(ShortcutEntry(&foreign())), None);
    let unknown = Map::new()
        .with("Exe", Value::String("\"/usr/bin/irori\"".into()))
        .with("LaunchOptions", Value::String("--launch \"nope/1\"".into()));
    assert_eq!(entry_game(ShortcutEntry(&unknown)), None);
}

#[test]
fn updates_only_its_own_fields_of_its_own_entries() {
    let icons = Path::new("/data/irori/icons");
    let id = GameId::new(Runner::Gog, "1");
    let mut file = ShortcutsFile::empty();
    file.push(foreign());
    // An older Irori's entry the user renamed, filed and re-iconed.
    let mut old = Map::new()
        .with("AppName", Value::String("Hades (mine)".into()))
        .with("Exe", Value::String("\"/old/irori\"".into()))
        .with("StartDir", Value::String("\"/old\"".into()))
        .with("icon", Value::String("/home/me/hades.png".into()))
        .with("LaunchOptions", Value::String("--launch \"gog/1\"".into()))
        .with("AllowOverlay", Value::Int32(0));
    old.push(
        "tags",
        Value::Map(Map::new().with("0", Value::String("Roguelikes".into()))),
    );
    let old_id = shortcut_id("\"/old/irori\"", "Hades (mine)");
    file.push(old);
    let before_foreign = foreign();

    let new = wanted(&id, "/new/irori", Some("/data/irori/icons/gog-1.png"));
    assert_eq!(upsert(&mut file, &id, &new, icons), Upsert::Updated);
    assert_eq!(upsert(&mut file, &id, &new, icons), Upsert::Unchanged);
    let entries: Vec<_> = file.entries().collect();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        entries[0].0, &before_foreign,
        "another program's entry stays"
    );
    let e = entries[1];
    assert_eq!(e.exe(), "\"/new/irori\"");
    assert_eq!(e.launch_options(), "--launch \"gog/1\" --wait");
    assert_eq!(e.0.str_ci(ID_KEY), "gog/1");
    // The user's name, icon, collections and overlay stay; the art
    // keeps the ID it had.
    assert_eq!(e.app_name(), "Hades (mine)");
    assert_eq!(e.0.str_ci("icon"), "/home/me/hades.png");
    assert_eq!(e.0.get_ci("AllowOverlay"), Some(&Value::Int32(0)));
    assert_eq!(
        e.0.get_ci("tags")
            .and_then(Value::as_map)
            .unwrap()
            .str_ci("0"),
        "Roguelikes"
    );
    assert_eq!(e.app_id(), Some(old_id as u32));

    // A game not there yet is appended whole.
    let other = GameId::new(Runner::Legendary, "Fortnite");
    assert_eq!(
        upsert(
            &mut file,
            &other,
            &wanted(&other, "/new/irori", None),
            icons
        ),
        Upsert::Added
    );
    assert_eq!(own_games(&file).len(), 2);

    // Removing touches Irori's entries only.
    let removed = remove_own(&mut file, |_| true);
    assert_eq!(removed.len(), 2);
    assert_eq!(file.entries().count(), 1);
    assert_eq!(file.entries().next().unwrap().0, &before_foreign);
}

/// An entry whose `appid` is 0 gets the ID Steam computes, so its art is
/// named after a real ID.
#[test]
fn an_appid_of_zero_is_computed() {
    let icons = Path::new("/data/irori/icons");
    let id = GameId::new(Runner::Gog, "1");
    let mut zero = wanted(&id, "/usr/bin/irori", None);
    *zero.get_ci_mut("appid").unwrap() = Value::Int32(0);
    assert_eq!(ShortcutEntry(&zero).app_id(), None);
    let mut file = ShortcutsFile::empty();
    file.push(zero);
    let new = wanted(&id, "/usr/bin/irori", None);
    assert_eq!(upsert(&mut file, &id, &new, icons), Upsert::Updated);
    let e = file.entries().next().unwrap();
    let computed = shortcut_id("\"/usr/bin/irori\"", "Hades");
    assert_ne!(computed, 0);
    assert_eq!(e.app_id(), Some(computed as u32));
    assert_eq!(e.0.get_ci("appid"), Some(&Value::Int32(computed)));
    assert_eq!(upsert(&mut file, &id, &new, icons), Upsert::Unchanged);
}

#[test]
fn replaces_its_own_icon_only() {
    let icons = Path::new("/data/irori/icons");
    let id = GameId::new(Runner::Gog, "1");
    let mut file = ShortcutsFile::empty();
    file.push(wanted(&id, "/x/irori", Some("/data/irori/icons/old.png")));
    let new = wanted(&id, "/x/irori", Some("/data/irori/icons/gog-1.png"));
    assert_eq!(upsert(&mut file, &id, &new, icons), Upsert::Updated);
    assert_eq!(
        file.entries().next().unwrap().0.str_ci("icon"),
        "/data/irori/icons/gog-1.png"
    );
}

#[tokio::test]
async fn backs_up_and_reads_every_write_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shortcuts.vdf");
    let mut first = ShortcutsFile::empty();
    first.push(foreign());
    write_checked(&path, &first).await.unwrap();
    assert!(!backup_path(&path).exists(), "nothing to back up yet");

    let id = GameId::new(Runner::Gog, "1");
    let mut second = first.clone();
    second.push(wanted(&id, "/x/irori", None));
    write_checked(&path, &second).await.unwrap();
    assert_eq!(std::fs::read(backup_path(&path)).unwrap(), first.to_bytes());
    assert_eq!(std::fs::read(&path).unwrap(), second.to_bytes());

    // A write that doesn't read back as written puts the old file back.
    std::fs::write(&path, b"garbage").unwrap();
    let err = verify_or_restore(&path, &second.to_bytes(), Some(&first.to_bytes()))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("previous file"), "{err:#}");
    assert_eq!(std::fs::read(&path).unwrap(), first.to_bytes());
    // With no previous file, the bad one goes.
    std::fs::write(&path, b"garbage").unwrap();
    assert!(
        verify_or_restore(&path, &second.to_bytes(), None)
            .await
            .is_err()
    );
    assert!(!path.exists());
}

#[test]
fn splits_options_as_irori_writes_them() {
    assert_eq!(
        split_options(r#"run x --launch "gog/a \"b\" c" --wait"#),
        ["run", "x", "--launch", "gog/a \"b\" c", "--wait"]
    );
    assert_eq!(split_options(r#""" x"#), ["", "x"]);
}

#[test]
fn preserves_extension_entries_under_suppression_or_pending_consent() {
    let ext_a = GameId::new(Runner::extension("community.alpha").unwrap(), "g1");
    let ext_b = GameId::new(Runner::extension("community.beta").unwrap(), "g2");
    let gog = GameId::new(Runner::Gog, "99");

    let mut file = ShortcutsFile::empty();
    file.push(wanted(&ext_a, "/usr/bin/irori", None));
    file.push(wanted(&ext_b, "/usr/bin/irori", None));
    file.push(wanted(&gog, "/usr/bin/irori", None));

    // Both extension entries parse via Runner::from_id.
    assert_eq!(
        own_games(&file),
        HashSet::from([ext_a.clone(), ext_b.clone(), gog.clone()])
    );

    // Under --safe-mode suppression, neither extension entry is removed.
    let mut safe_file = file.clone();
    let removed_safe =
        remove_own_preserving_extensions(&mut safe_file, true, &HashSet::new(), |_| true);
    assert_eq!(removed_safe.len(), 1);
    assert_eq!(
        own_games(&safe_file),
        HashSet::from([ext_a.clone(), ext_b.clone()])
    );

    // Under PendingConsent for community.alpha only, alpha stays while beta and gog are removed.
    let pending = HashSet::from(["community.alpha".to_string()]);
    let removed_pending = remove_own_preserving_extensions(&mut file, false, &pending, |_| true);
    assert_eq!(removed_pending.len(), 2);
    assert_eq!(own_games(&file), HashSet::from([ext_a]));
}
