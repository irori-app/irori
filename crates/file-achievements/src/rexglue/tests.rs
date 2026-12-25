use super::*;

/// Helper: convert Unix seconds to Windows NT FILETIME ticks.
fn unix_to_filetime(unix_secs: u64) -> u64 {
    WINDOWS_EPOCH_TO_UNIX_TICKS + unix_secs * TICKS_PER_SECOND
}

#[test]
fn converts_windows_filetime_to_rfc3339() {
    // 2026-06-15T12:30:00Z -> 1781526600 Unix seconds.
    let unix = parse_rfc3339("2026-06-15T12:30:00Z").unwrap() as u64;
    let ft = unix_to_filetime(unix);
    assert_eq!(
        filetime_to_rfc3339(ft).as_deref(),
        Some("2026-06-15T12:30:00Z")
    );
    assert_eq!(filetime_to_rfc3339(0), None);
    assert_eq!(filetime_to_rfc3339(WINDOWS_EPOCH_TO_UNIX_TICKS - 1), None);
    assert_eq!(filetime_to_rfc3339(WINDOWS_EPOCH_TO_UNIX_TICKS), None);
}

#[test]
fn parses_upstream_rexglue_table_and_legacy_array_formats() {
    let unix1 = parse_rfc3339("2026-06-20T18:00:00Z").unwrap() as u64;
    let unix2 = parse_rfc3339("2026-06-21T09:15:30Z").unwrap() as u64;
    let toml_text = format!(
        "# Achievement unlock state managed by the ReXGlue runtime\n\n\
         [unlocked.1]\nfiletime = {}\n\n\
         [unlocked.7]\nfiletime = {}\n\n\
         [unlocked.0]\nfiletime = {}\n\n\
         [unlocked.bad_id]\nfiletime = {}\n\n\
         [unlocked.9]\nfiletime = 0\n",
        unix_to_filetime(unix1),
        unix_to_filetime(unix2),
        unix_to_filetime(unix1),
        unix_to_filetime(unix1),
    );
    let parsed = parse_unlock_toml(&toml_text).unwrap();
    assert_eq!(parsed.len(), 3);
    assert_eq!(
        parsed.get(&1).and_then(Option::as_deref),
        Some("2026-06-20T18:00:00Z")
    );
    assert_eq!(
        parsed.get(&7).and_then(Option::as_deref),
        Some("2026-06-21T09:15:30Z")
    );
    assert_eq!(parsed.get(&9), Some(&None));
    assert!(!parsed.contains_key(&0));

    // Legacy ReXGlue array format: `unlocked = [1, 4, 0]`.
    let legacy = parse_unlock_toml("unlocked = [1, 4, 0]\n").unwrap();
    assert_eq!(legacy.len(), 2);
    assert_eq!(legacy.get(&1), Some(&None));
    assert_eq!(legacy.get(&4), Some(&None));
}

#[test]
fn parses_optional_rfc3339_toml_datetime_and_unix_timestamps() {
    let toml_text = r#"
[unlocked.1]
unlocked_at = 2026-05-01T10:20:30Z

[unlocked.2]
unlocked_at = "2026-05-02T11:22:33Z"

[unlocked.3]
timestamp = 1700000000
"#;
    let parsed = parse_unlock_toml(toml_text).unwrap();
    assert_eq!(
        parsed.get(&1).and_then(Option::as_deref),
        Some("2026-05-01T10:20:30Z")
    );
    assert_eq!(
        parsed.get(&2).and_then(Option::as_deref),
        Some("2026-05-02T11:22:33Z")
    );
    assert_eq!(
        parsed.get(&3).and_then(Option::as_deref),
        rfc3339_from_unix(1_700_000_000).as_deref()
    );
}

#[test]
fn rejects_malformed_truncated_and_oversized_files_without_panicking() {
    assert!(parse_unlock_toml("[unlocked.1\nfiletime = ").is_err());
    assert!(parse_unlock_toml("unlocked = [1, 2").is_err());

    let dir = tempfile::tempdir().unwrap();
    let ach_dir = dir.path().join("achievements");
    std::fs::create_dir_all(&ach_dir).unwrap();

    // Malformed TOML returns Err from discover_in_dirs so callers keep cache.
    let bad = ach_dir.join("4D5307E6.toml");
    std::fs::write(&bad, "[unlocked.1\nfiletime = ???").unwrap();
    assert!(discover_in_dirs(&[dir.path().to_path_buf()]).is_err());

    // Non-UTF-8 bytes return Err cleanly.
    std::fs::write(&bad, [0xff, 0xfe, 0x00, 0x80]).unwrap();
    assert!(discover_in_dirs(&[dir.path().to_path_buf()]).is_err());

    // Oversized file exceeds MAX_REXGLUE_TOML_BYTES and fails before full load.
    let small_limit_path = dir.path().join("small.toml");
    std::fs::write(&small_limit_path, "123456").unwrap();
    let err = read_bounded_utf8(&small_limit_path, 5).unwrap_err();
    assert!(format!("{err:#}").contains("exceeds maximum ReXGlue TOML size"));

    // Empty file returns Ok(None) cleanly without error.
    std::fs::write(&bad, "").unwrap();
    assert!(
        discover_in_dirs(&[dir.path().to_path_buf()])
            .unwrap()
            .is_none()
    );
}

#[test]
fn discovers_case_insensitive_paths_metadata_and_local_icons() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("recomp-data").join("halo3");
    let install_dir = dir.path().join("games").join("halo3");
    let ach_dir = data_dir.join("Achievements");
    let meta_dir = install_dir.join("metadata");
    let icons_dir = meta_dir.join("icons");
    std::fs::create_dir_all(&ach_dir).unwrap();
    std::fs::create_dir_all(&icons_dir).unwrap();

    let icon_file = icons_dir.join("101.png");
    std::fs::write(&icon_file, b"\x89PNG").unwrap();

    let unix = parse_rfc3339("2026-07-04T20:00:00Z").unwrap() as u64;
    std::fs::write(
        ach_dir.join("4d5307e6.toml"),
        format!(
            "[unlocked.1]\nfiletime = {}\n\n[unlocked.99]\nfiletime = {}\n",
            unix_to_filetime(unix),
            unix_to_filetime(unix)
        ),
    )
    .unwrap();

    std::fs::write(
        meta_dir.join("achievements.toml"),
        r#"
[[achievements]]
id = 1
label = "Landfall"
description = "Finished the first mission."
unachieved_description = "Finish the first mission."
gamerscore = 20
icon_path = "icons/101.png"
flags = 8

[[achievements]]
id = 2
label = "Secret Legend"
description = "Found the hidden skull."
unachieved_description = "Secret achievement."
gamerscore = 50
icon_path = "../escape.png"
flags = 4
"#,
    )
    .unwrap();

    let set = discover_in_dirs(&[data_dir, install_dir])
        .unwrap()
        .expect("should discover ReXGlue set");
    assert_eq!(set.title_id.as_deref(), Some("4D5307E6"));
    assert_eq!(set.achievements.len(), 3);

    let first = &set.achievements[0];
    assert_eq!(first.id, "1");
    assert_eq!(first.name, "Landfall");
    assert_eq!(first.description, "Finished the first mission.");
    assert_eq!(first.points, 20);
    assert!(first.visible);
    assert_eq!(first.unlocked_at.as_deref(), Some("2026-07-04T20:00:00Z"));
    assert_eq!(
        first.image_unlocked,
        format!("file://{}", icon_file.display())
    );
    assert_eq!(first.source, Some(AchievementSource::LocalFile));

    let second = &set.achievements[1];
    assert_eq!(second.id, "2");
    assert!(!second.is_unlocked());
    assert!(!second.visible, "flag 4 without 0x08 bit is secret");
    assert_eq!(second.description, "Secret achievement.");
    assert!(second.image_unlocked.is_empty(), "path traversal rejected");

    // Unlocked ID missing from metadata is still preserved.
    let extra = &set.achievements[2];
    assert_eq!(extra.id, "99");
    assert_eq!(extra.name, "Achievement #99");
    assert_eq!(extra.unlocked_at.as_deref(), Some("2026-07-04T20:00:00Z"));
}

#[test]
fn isolates_multiple_ports_and_merges_same_title_keeping_earliest_date() {
    let dir = tempfile::tempdir().unwrap();
    let game_a_data = dir.path().join("data-a");
    let game_a_install = dir.path().join("install-a");
    let game_b_data = dir.path().join("data-b");
    std::fs::create_dir_all(game_a_data.join("achievements")).unwrap();
    std::fs::create_dir_all(game_a_install.join("user").join("achievements")).unwrap();
    std::fs::create_dir_all(game_b_data.join("achievements")).unwrap();

    let earlier = parse_rfc3339("2026-01-10T08:00:00Z").unwrap() as u64;
    let later = parse_rfc3339("2026-02-10T08:00:00Z").unwrap() as u64;

    // Game A has the same Title ID in both app_data_dir and install/user/achievements.
    std::fs::write(
        game_a_data.join("achievements").join("4D5307E6.toml"),
        format!("[unlocked.1]\nfiletime = {}\n", unix_to_filetime(later)),
    )
    .unwrap();
    std::fs::write(
        game_a_install
            .join("user")
            .join("achievements")
            .join("4D5307E6.toml"),
        format!(
            "[unlocked.1]\nfiletime = {}\n\n[unlocked.2]\nfiletime = {}\n",
            unix_to_filetime(earlier),
            unix_to_filetime(later)
        ),
    )
    .unwrap();

    // Game B has a completely different Title ID and unlocks.
    std::fs::write(
        game_b_data.join("achievements").join("534507D4.toml"),
        format!("[unlocked.42]\nfiletime = {}\n", unix_to_filetime(later)),
    )
    .unwrap();

    let set_a = discover_in_dirs(&[game_a_data, game_a_install])
        .unwrap()
        .expect("game A achievements");
    let ids_a: Vec<&str> = set_a.achievements.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids_a, ["1", "2"]);
    assert_eq!(
        set_a.achievements[0].unlocked_at.as_deref(),
        Some("2026-01-10T08:00:00Z"),
        "earliest timestamp wins when merging duplicate files"
    );

    let set_b = discover_in_dirs(&[game_b_data])
        .unwrap()
        .expect("game B achievements");
    let ids_b: Vec<&str> = set_b.achievements.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids_b, ["42"]);
}

#[test]
fn watch_paths_includes_future_achievement_dirs_and_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("port");
    std::fs::create_dir_all(&root).unwrap();

    let paths = watch_paths(std::slice::from_ref(&root));
    assert!(paths.contains(&root.join("achievements")));
    assert!(paths.contains(&root.join("user").join("achievements")));

    // Once an unlock file exists, watch_paths also lists it explicitly.
    let ach_dir = root.join("achievements");
    std::fs::create_dir_all(&ach_dir).unwrap();
    let file = ach_dir.join("4D5307E6.toml");
    std::fs::write(&file, "").unwrap();
    let paths_after = watch_paths(&[root]);
    assert!(paths_after.contains(&file));
}
