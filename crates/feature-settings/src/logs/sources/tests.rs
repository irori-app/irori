use super::*;

#[tokio::test]
async fn scans_app_rotated_crash_and_game_sources() {
    crate::i18n::register();
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path();
    let app_log = logs.join("irori.log");
    let old_log = logs.join("irori.log.old");
    let games = logs.join("games");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::write(&app_log, "2026-11-28T11:32:01.000Z  INFO irori: starting\n").unwrap();
    std::fs::write(
        &old_log,
        "2026-11-28T02:10:01.000Z  WARN irori: old warning\n",
    )
    .unwrap();
    let crash_a = logs.join(format!("{}1765559700.txt", irori_core_io::crash::PREFIX));
    let crash_b = logs.join(format!("{}1765559800.txt", irori_core_io::crash::PREFIX));
    std::fs::write(&crash_a, "message: panic A\n").unwrap();
    std::fs::write(&crash_b, "message: panic B\n").unwrap();

    let game_log = games.join("epic-hades2.log");
    std::fs::write(&game_log, "0124:err:module:import_dll missing\n").unwrap();

    let mut map = HashMap::new();
    let gid = GameId {
        runner: irori_core::Runner::Legendary,
        app_name: "hades2".into(),
    };
    map.insert(
        game_log.clone(),
        (gid.clone(), SharedString::from("Hades II"), false),
    );

    let sources = scan_sources(
        logs,
        &app_log,
        &map,
        "Current".into(),
        "Previous".into(),
        "Install".into(),
    )
    .await;
    assert_eq!(sources.len(), 5);
    assert_eq!(sources[0].kind, SourceKind::AppCurrent);
    assert!(sources[0].subtitle.is_none());
    assert_eq!(sources[0].summary.lines, 1);
    assert_eq!(sources[0].summary.errors, 0);
    assert_eq!(sources[1].kind, SourceKind::AppPrevious);
    assert_eq!(sources[1].summary.warnings, 1);
    assert_eq!(sources[2].kind, SourceKind::Crash);
    assert_eq!(sources[3].kind, SourceKind::Crash);
    assert_ne!(
        sources[2].upload_name, sources[3].upload_name,
        "each crash report must get a unique upload_name"
    );
    assert_eq!(sources[4].kind, SourceKind::Game(Some(gid)));
    assert_eq!(sources[4].title.as_ref(), "Hades II");
    assert!(sources[4].subtitle.is_none());
    assert_eq!(sources[4].summary.errors, 1);
}
