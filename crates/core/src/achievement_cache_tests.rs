use super::*;

#[tokio::test]
async fn serves_fresh_then_stale_answers() {
    let dir = tempfile::tempdir().unwrap();
    let cache = AchievementCache::new(dir.path().join("a.json"), 600);
    assert!(cache.get("620", "en").await.is_none());
    let list = vec![Achievement {
        id: "a".into(),
        ..Default::default()
    }];
    cache.put("620", "en", &list).await;
    cache.put("6200", "en", &list).await;
    let got = cache.get("620", "en").await.unwrap();
    assert!(got.fresh);
    assert_eq!(got.list, list);
    cache.forget("620").await;
    assert!(!cache.get("620", "en").await.unwrap().fresh);
    assert!(cache.get("6200", "en").await.unwrap().fresh);
}

#[tokio::test]
async fn migrates_legacy_json_once_and_uses_wal_mode() {
    let dir = tempfile::tempdir().unwrap();
    let legacy_path = dir.path().join("achievements.json");
    let now = util::unix_now();
    let legacy_list = vec![Achievement {
        id: "legacy-1".into(),
        name: "Migrated".into(),
        points: 15,
        ..Default::default()
    }];
    let mut legacy_map = HashMap::new();
    legacy_map.insert(
        "steam:400:en".to_owned(),
        LegacyEntry {
            at: now,
            list: legacy_list.clone(),
        },
    );
    json_store::write(&legacy_path, &legacy_map).unwrap();

    let cache = AchievementCache::new(&legacy_path, 600);
    let migrated = cache.get("steam:400", "en").await.unwrap();
    assert!(migrated.fresh);
    assert_eq!(migrated.list, legacy_list);
    assert!(cache.db_path().is_file());

    // Verify SQLite journal mode is WAL.
    let conn = Connection::open(cache.db_path()).unwrap();
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode.to_ascii_lowercase(), "wal");
    drop(conn);

    // Overwrite entry in SQLite; reopening must NOT re-import legacy JSON.
    let updated = vec![Achievement {
        id: "updated-2".into(),
        name: "Updated".into(),
        points: 30,
        ..Default::default()
    }];
    cache.put("steam:400", "en", &updated).await;

    let reopened = AchievementCache::new(&legacy_path, 600);
    let got = reopened.get("steam:400", "en").await.unwrap();
    assert_eq!(got.list, updated);
}

#[tokio::test]
async fn clear_wipes_sqlite_wal_and_legacy_files_and_allows_reuse() {
    let dir = tempfile::tempdir().unwrap();
    let legacy_path = dir.path().join("achievements.json");
    let mut legacy_map = HashMap::new();
    legacy_map.insert(
        "ra:100:en".to_owned(),
        LegacyEntry {
            at: util::unix_now(),
            list: vec![Achievement {
                id: "old".into(),
                ..Default::default()
            }],
        },
    );
    json_store::write(&legacy_path, &legacy_map).unwrap();

    let cache = AchievementCache::new(&legacy_path, 600);
    assert!(cache.get("ra:100", "en").await.is_some());
    cache
        .put(
            "ra:200",
            "en",
            &[Achievement {
                id: "active".into(),
                ..Default::default()
            }],
        )
        .await;
    assert!(cache.db_path().is_file());

    cache.clear().await;

    assert!(!cache.db_path().exists());
    assert!(!sidecar_path(cache.db_path(), "-wal").exists());
    assert!(!sidecar_path(cache.db_path(), "-shm").exists());
    assert!(!legacy_path.exists());
    assert!(cache.get("ra:100", "en").await.is_none());
    assert!(cache.get("ra:200", "en").await.is_none());

    let fresh = vec![Achievement {
        id: "after-clear".into(),
        name: "Fresh".into(),
        ..Default::default()
    }];
    cache.put("ra:200", "en", &fresh).await;
    let got = cache.get("ra:200", "en").await.unwrap();
    assert!(got.fresh);
    assert_eq!(got.list, fresh);
}

#[test]
fn reads_achievements_cached_before_groups() {
    let old: Achievement =
        serde_json::from_str(r#"{"id": "a", "name": "First", "visible": true}"#).unwrap();
    assert_eq!(old.group, None);
    let grouped = Achievement {
        id: "b".into(),
        group: Some(crate::AchievementGroup {
            id: "2".into(),
            name: "The Island".into(),
            dlc_app_id: Some("1500".into()),
            order: 1,
            achievable: Some(false),
            completed_at: None,
        }),
        ..Default::default()
    };
    let json = serde_json::to_string(&grouped).unwrap();
    assert_eq!(serde_json::from_str::<Achievement>(&json).unwrap(), grouped);
    // Sets cached before the account's state of them was read.
    let old: Achievement = serde_json::from_str(
        r#"{"id": "c", "group": {"id": "2", "name": "The Island", "dlc_app_id": "1500", "order": 1}}"#,
    )
    .unwrap();
    let group = old.group.unwrap();
    assert_eq!(
        (group.achievable, group.completed_at.as_deref()),
        (None, None)
    );
    assert!(!group.unearnable());
}
