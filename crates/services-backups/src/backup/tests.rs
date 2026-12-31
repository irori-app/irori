use super::*;
use crate::BackupsServiceExt as _;
use irori_services::Backend;

fn session(game: &str, started: &str) -> Session {
    Session {
        game: game.into(),
        started: started.into(),
        seconds: 60,
        ..Default::default()
    }
}

#[test]
fn library_merges_without_losing_current_data() {
    let mut d = irori_services::UserData::default();
    d.favourites.insert("gog:1".into());
    d.categories
        .entry("RPG".into())
        .or_default()
        .insert("gog:1".into());
    let lib = LibraryBackup {
        favourites: ["gog:2".to_string()].into(),
        categories: [("RPG".to_string(), ["gog:3".to_string()].into())].into(),
        overrides: [(
            "gog:1".to_string(),
            GameOverrides {
                title: Some("Mine".into()),
                ..Default::default()
            },
        )]
        .into(),
        ratings: [("gog:1".to_string(), 4), ("gog:2".to_string(), 9)].into(),
        ..Default::default()
    };
    merge_library(&mut d, &lib);
    assert_eq!(d.favourites.len(), 2);
    assert_eq!(d.categories["RPG"].len(), 2);
    assert_eq!(d.overrides["gog:1"].title.as_deref(), Some("Mine"));
    assert_eq!(d.ratings["gog:1"], 4);
    assert_eq!(d.ratings["gog:2"], irori_services::userdata::MAX_RATING);
}

#[test]
fn smart_categories_and_looks_survive_a_backup_and_restore() {
    let smart: irori_services::SmartCategory = serde_json::from_str(
        r#"{"name": "Short", "match": "any", "colour": "blue",
            "rules": [{"rule": "hltb", "maxHours": 8},
                      {"rule": "moonPhase", "phase": "full"}],
            "leaveOut": [], "sharedWith": ["friend"]}"#,
    )
    .unwrap();
    let mut user = irori_services::UserData::default();
    user.categories.insert("RPG".into(), BTreeSet::new());
    user.smart_categories.insert("s-1".into(), smart.clone());
    let look = irori_services::CategoryLook {
        pinned: true,
        ..Default::default()
    };
    user.category_looks.insert("RPG".into(), look.clone());
    let lib = LibraryBackup {
        categories: user.categories.clone(),
        smart_categories: user.smart_categories.clone(),
        category_looks: user.category_looks.clone(),
        ..Default::default()
    };
    let text = serde_json::to_string(&lib).unwrap();
    let back: LibraryBackup = serde_json::from_str(&text).unwrap();
    assert_eq!(back, lib);

    let mut d = irori_services::UserData::default();
    // One edited since the backup stays as it is now.
    let mut edited = smart.clone();
    edited.name = "Shorter".into();
    d.smart_categories.insert("s-1".into(), edited.clone());
    merge_library(&mut d, &back);
    assert_eq!(d.smart_categories["s-1"], edited);
    assert_eq!(d.category_looks["RPG"], look);

    let mut d = irori_services::UserData::default();
    merge_library(&mut d, &back);
    assert_eq!(d.smart_categories["s-1"], smart);
    let again = serde_json::to_value(&d.smart_categories["s-1"]).unwrap();
    assert_eq!(again["sharedWith"][0], "friend");
    assert_eq!(again["rules"][1]["phase"], "full");
}

#[test]
fn field_rules_survive_a_backup_and_restore() {
    use irori_services::field_rules::Field;
    let mut user = irori_services::UserData::default();
    user.field_rules
        .set(Field::Genre, "Role-playing (RPG)", Some("RPG"));
    user.field_rules.set(Field::Company, "Unknown", Some(""));
    let lib = LibraryBackup {
        field_rules: user.field_rules.clone(),
        ..Default::default()
    };
    let back: LibraryBackup = serde_json::from_str(&serde_json::to_string(&lib).unwrap()).unwrap();
    assert_eq!(back, lib);

    let mut d = irori_services::UserData::default();
    // A rule changed since the backup keeps its current value.
    d.field_rules
        .set(Field::Genre, "Role-playing (RPG)", Some("Role-playing"));
    merge_library(&mut d, &back);
    assert_eq!(
        d.field_rules.rule(Field::Genre, "Role-playing (RPG)"),
        Some("Role-playing")
    );
    assert_eq!(d.field_rules.rule(Field::Company, "unknown"), Some(""));
}

#[test]
fn journal_notes_travel_with_the_library_part() {
    let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 2).unwrap();
    let mut journal = Journal::new();
    journal.entry("gog:1".into()).or_default().insert(
        day,
        vec![irori_services::JournalEntry {
            id: "n1".into(),
            text: "Found the hidden lift".into(),
            updated: "2026-11-02T20:00:00Z".into(),
            ..Default::default()
        }],
    );
    let backup = Backup {
        library: Some(LibraryBackup {
            journal: journal.clone(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let text = serde_json::to_string(&backup).unwrap();
    let back: Backup = serde_json::from_str(&text).unwrap();
    let mut d = irori_services::UserData::default();
    merge_library(&mut d, back.library.as_ref().unwrap());
    assert_eq!(d.journal, journal);
    // Backups from before the journal restore without notes.
    let old: LibraryBackup = serde_json::from_str(r#"{"favourites":["gog:1"]}"#).unwrap();
    assert!(old.journal.is_empty());
    // Backups from before several notes a day restore their day notes.
    let old: LibraryBackup = serde_json::from_str(
        r#"{"journal":{"gog:2":{"2026-11-01":{"text":"Old note","updated":"2026-11-01T20:00:00Z"}}}}"#,
    )
    .unwrap();
    merge_library(&mut d, &old);
    let notes = d.journal_day(
        "gog:2",
        chrono::NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(),
    );
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].text, "Old note");
    assert_eq!(d.journal["gog:1"], journal["gog:1"]);
}

#[test]
fn play_statuses_merge_by_date_and_goals_never_replace_current_ones() {
    use irori_services::play_status::PlayStatus;
    let record = |status, since: &str| PlayStatusRecord {
        status,
        since: since.into(),
    };
    let mut d = irori_services::UserData::default();
    d.play_status.insert(
        "gog:1".into(),
        record(PlayStatus::Beaten, "2026-10-01T10:00:00Z"),
    );
    d.play_status.insert(
        "gog:2".into(),
        record(PlayStatus::Playing, "2026-01-01T10:00:00Z"),
    );
    d.backlog_goals.insert(2026, 12);
    let lib = LibraryBackup {
        play_status: [
            (
                "gog:1".to_string(),
                record(PlayStatus::Playing, "2026-09-01T10:00:00+02:00"),
            ),
            (
                "gog:2".to_string(),
                record(PlayStatus::Abandoned, "2026-03-01T10:00:00Z"),
            ),
            (
                "gog:3".to_string(),
                record(PlayStatus::PlanToPlay, "2025-03-01T10:00:00Z"),
            ),
        ]
        .into(),
        backlog_goals: [(2026, 4), (2025, 6)].into(),
        ..Default::default()
    };
    merge_library(&mut d, &lib);
    assert_eq!(d.play_status["gog:1"].status, PlayStatus::Beaten);
    assert_eq!(d.play_status["gog:2"].status, PlayStatus::Abandoned);
    assert_eq!(d.play_status["gog:3"].status, PlayStatus::PlanToPlay);
    assert_eq!(d.backlog_goals, [(2025, 6), (2026, 12)].into());
}

#[test]
fn playtime_keeps_the_larger_total_and_the_full_span() {
    let current = BTreeMap::from([(
        "gog:1".to_string(),
        PlaytimeRecord {
            total_minutes: 120,
            extra_seconds: 0,
            last_played: Some("2026-10-23T10:00:00Z".into()),
            first_played: Some("2026-05-01T10:00:00Z".into()),
            ..Default::default()
        },
    )]);
    let backup = BTreeMap::from([
        (
            "gog:1".to_string(),
            PlaytimeRecord {
                total_minutes: 90,
                extra_seconds: 30,
                last_played: Some("2026-09-01T10:00:00Z".into()),
                first_played: Some("2025-01-01T10:00:00Z".into()),
                ..Default::default()
            },
        ),
        (
            "gog:2".to_string(),
            PlaytimeRecord {
                total_minutes: 5,
                ..Default::default()
            },
        ),
    ]);
    let mut user = irori_services::userdata::UserData {
        playtime: current,
        ..Default::default()
    };
    merge_playtime(
        &mut user,
        &PlaytimeBackup {
            records: backup,
            ..Default::default()
        },
    );
    let one = &user.playtime["gog:1"];
    assert_eq!(one.total_minutes, 120);
    assert_eq!(one.last_played.as_deref(), Some("2026-10-23T10:00:00Z"));
    assert_eq!(one.first_played.as_deref(), Some("2025-01-01T10:00:00Z"));
    assert_eq!(user.playtime["gog:2"].total_minutes, 5);
}

#[test]
fn an_edited_playtime_restores_without_counting_twice() {
    // The backup: 60 counted minutes the user set to 600.
    let mut saved = irori_services::userdata::UserData::default();
    saved.playtime.insert(
        "gog:1".into(),
        PlaytimeRecord {
            total_minutes: 60,
            ..Default::default()
        },
    );
    saved.set_playtime("gog:1", Some(600 * 60));
    let backup = PlaytimeBackup {
        records: saved.playtime.clone(),
        adjust: saved.playtime_adjust.clone(),
        ..Default::default()
    };
    // Restored on a computer that counted 90 minutes itself.
    let mut user = irori_services::userdata::UserData::default();
    user.playtime.insert(
        "gog:1".into(),
        PlaytimeRecord {
            total_minutes: 90,
            ..Default::default()
        },
    );
    merge_playtime(&mut user, &backup);
    assert_eq!(user.playtime["gog:1"].total_minutes, 90 + 540);
    assert_eq!(user.counted_seconds("gog:1"), 90 * 60);
    // Restoring twice changes nothing.
    merge_playtime(&mut user, &backup);
    assert_eq!(user.playtime["gog:1"].total_minutes, 90 + 540);
}

#[test]
fn sessions_merge_without_duplicates_in_order() {
    let merged = merge_sessions(
        vec![
            session("gog:1", "2026-10-02"),
            session("gog:1", "2026-10-03"),
        ],
        &[
            session("gog:1", "2026-10-02"),
            session("gog:2", "2026-10-01"),
        ],
    );
    let starts: Vec<&str> = merged.iter().map(|s| s.started.as_str()).collect();
    assert_eq!(starts, ["2026-10-01", "2026-10-02", "2026-10-03"]);
}

#[test]
fn csv_quotes_what_needs_it() {
    let game = ExportedGame {
        title: "Baldur's Gate: \"Enhanced\", Edition".into(),
        store: "GOG".into(),
        app_name: "1".into(),
        installed: true,
        platform: "Windows".into(),
        install_path: "/games/bg".into(),
        size_bytes: 10,
        playtime_minutes: 61,
        last_played: String::new(),
        favourite: true,
        hidden: false,
        categories: vec!["RPG".into(), "Classics".into()],
        release_date: "1998-12-21".into(),
        score: Some(91),
        date_added: String::new(),
        ..Default::default()
    };
    let csv = to_csv(&[game]);
    let row = csv.lines().nth(1).unwrap();
    assert!(row.starts_with("\"Baldur's Gate: \"\"Enhanced\"\", Edition\",GOG,1,true,"));
    assert!(row.contains(",RPG; Classics,1998-12-21,91,"));
    assert_eq!(csv.lines().count(), 2);
}

#[test]
fn backups_round_trip_and_reject_other_files() {
    let backup = Backup {
        format: FORMAT.into(),
        version: VERSION,
        library: Some(LibraryBackup::default()),
        ..Default::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.json");
    std::fs::write(&path, serde_json::to_string(&backup).unwrap()).unwrap();
    let read = Backend::read_backup(&path).unwrap();
    assert_eq!(read, backup);
    assert!(read.parts().library && !read.parts().settings);
    std::fs::write(&path, "{\"format\": \"something\"}").unwrap();
    assert!(Backend::read_backup(&path).is_err());
    let newer = Backup {
        version: VERSION + 1,
        ..backup
    };
    std::fs::write(&path, serde_json::to_string(&newer).unwrap()).unwrap();
    assert!(Backend::read_backup(&path).is_err());
}

#[test]
fn removed_games_come_back_from_a_backup_and_newer_removals_stay() {
    let removed = |title: &str, at: &str| irori_services::RemovedGame {
        title: title.into(),
        removed_at: at.into(),
    };
    let backup = Backup {
        library: Some(LibraryBackup {
            removed: [
                (
                    "steam:1".to_string(),
                    removed("Demo", "2026-12-01T10:00:00Z"),
                ),
                ("gog:2".to_string(), removed("Gift", "2026-12-01T10:00:00Z")),
            ]
            .into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let text = serde_json::to_string(&backup).unwrap();
    let back: Backup = serde_json::from_str(&text).unwrap();
    let mut d = irori_services::UserData::default();
    let newer = removed("Gift", "2026-12-20T10:00:00Z");
    d.removed.insert("gog:2".into(), newer.clone());

    merge_library(&mut d, back.library.as_ref().unwrap());

    assert_eq!(d.removed["steam:1"].title, "Demo");
    assert_eq!(d.removed["gog:2"], newer, "a removal made since stays");
    // Backups from before removed games restore as before.
    let old: LibraryBackup = serde_json::from_str(r#"{"favourites":["gog:1"]}"#).unwrap();
    assert!(old.removed.is_empty());
}

#[test]
fn backup_prefixes_round_trip_remaps_paths_and_remains_optional() {
    use serde_json::json;
    // Legacy backup JSON without a `prefixes` field deserializes cleanly.
    let legacy: Backup =
        serde_json::from_str(r#"{"format":"irori-backup","version":1,"settings":{}}"#).unwrap();
    assert!(legacy.prefixes.is_none());

    // Backup carrying managed prefix configs remaps paths on another host and
    // preserves backward-compatible JSON shape.
    let backup = Backup {
        format: FORMAT.into(),
        version: VERSION,
        settings: Some(json!({})),
        prefixes: Some(json!({
            "version": 1,
            "prefixes": {
                "/home/alice/Prefixes/RPGs": {
                    "id": "rpgs",
                    "name": "RPGs",
                    "path": "/home/alice/Prefixes/RPGs",
                    "arch": "win64",
                    "settings": { "useGameMode": true }
                }
            }
        })),
        ..Default::default()
    };
    let remaps = [Remap {
        from: "/home/alice".into(),
        to: "/home/bob".into(),
    }];
    let (remapped, _) = backup.rewritten(&remaps, false);
    let text = serde_json::to_string(&remapped).unwrap();
    assert!(
        text.contains("/home/bob/Prefixes/RPGs"),
        "prefix path must be remapped: {text}"
    );
    let parsed: Backup = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed.prefixes, remapped.prefixes);
}
