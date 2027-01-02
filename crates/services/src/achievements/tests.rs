use super::*;
use irori_core::{Runner, util::parse_rfc3339};
use std::collections::{BTreeMap, BTreeSet};

fn a(id: &str, at: Option<&str>, rarity: f32, points: u32) -> Achievement {
    Achievement {
        id: id.into(),
        name: id.to_uppercase(),
        unlocked_at: at.map(String::from),
        rarity,
        points,
        ..Default::default()
    }
}

#[test]
fn sums_games_and_finds_the_rarest() {
    let g1 = GameAchievements::from_list(&[
        a("x", Some("2024-01-01T00:00:00Z"), 40.0, 5),
        a("y", Some("2024-03-01T00:00:00Z"), 2.0, 10),
        a("z", None, 1.0, 20),
    ]);
    assert_eq!(
        (g1.total, g1.unlocked, g1.points_unlocked, g1.points_total),
        (3, 2, 15, 35)
    );
    assert_eq!(g1.recent[0].id, "y");
    assert_eq!(g1.rarest.as_ref().unwrap().id, "y");
    let g2 = GameAchievements::from_list(&[a("p", Some("2024-02-01T00:00:00Z"), 0.5, 0)]);
    assert!(g2.is_perfect());
    let index = AchievementIndex {
        games: BTreeMap::from([("gog:1".into(), g1), ("steam:2".into(), g2)]),
        ..Default::default()
    };
    let t = index.totals(|_| true, 2);
    assert_eq!(
        (t.games, t.total, t.unlocked, t.perfect, t.points),
        (2, 4, 3, 1, 15)
    );
    assert_eq!(
        t.recent
            .iter()
            .map(|(_, u)| u.id.as_str())
            .collect::<Vec<_>>(),
        ["y", "p"]
    );
    assert_eq!(t.rarest.unwrap().1.id, "p");
    let only_gog = index.totals(|k| k.starts_with("gog:"), 10);
    assert_eq!(only_gog.games, 1);
    let jan = parse_rfc3339("2024-01-01T00:00:00Z").unwrap();
    let feb = parse_rfc3339("2024-02-15T00:00:00Z").unwrap();
    assert_eq!(index.unlocked_between(|_| true, jan, feb), 2);
}

#[test]
fn the_history_only_grows() {
    let first = GameAchievements::from_list(&[
        a("x", Some("2024-03-01T00:00:00Z"), 1.0, 0),
        a("y", Some("2024-01-01T00:00:00Z"), 1.0, 0),
    ]);
    // Another account (or a store that forgot): x is gone, y is dated
    // later, z is new.
    let mut later = GameAchievements::from_list(&[
        a("y", Some("2024-06-01T00:00:00Z"), 1.0, 0),
        a("z", Some("2024-05-01T00:00:00Z"), 1.0, 0),
        a("w", None, 1.0, 0),
    ]);
    later.keep_history(&first);
    let history: Vec<(&str, &str)> = later
        .history
        .iter()
        .map(|u| (u.id.as_str(), u.at.as_str()))
        .collect();
    assert_eq!(
        history,
        [
            ("z", "2024-05-01T00:00:00Z"),
            ("x", "2024-03-01T00:00:00Z"),
            ("y", "2024-01-01T00:00:00Z"),
        ],
        "newest first, each at its earliest time"
    );
    assert_eq!(later.unlocked, 2, "the totals follow the answer");
    assert!(
        later.unlocked_ids.contains("x"),
        "x isn't new if it returns"
    );
    assert_eq!(later.recent[0].id, "z");

    // Totals written before the history was kept: their latest unlocks.
    let mut old = first.clone();
    old.history.clear();
    let mut now = GameAchievements::from_list(&[]);
    now.keep_history(&old);
    assert_eq!(now.history.len(), 2);
    let index = AchievementIndex {
        games: BTreeMap::from([("gog:1".into(), now)]),
        ..Default::default()
    };
    let since = parse_rfc3339("2024-02-01T00:00:00Z").unwrap();
    assert_eq!(index.unlocked_between(|_| true, since, i64::MAX), 1);
    assert_eq!(index.totals(|_| true, 5).games, 0, "nothing to total");
}

#[test]
fn live_unlocks_come_oldest_first() {
    let list = [
        a("late", Some("2024-03-01T00:00:00Z"), 1.0, 0),
        a("undated", Some(""), 1.0, 0),
        a("early", Some("2024-01-01T00:00:00Z"), 1.0, 0),
    ];
    let refs: Vec<&Achievement> = list.iter().collect();
    let ids: Vec<&str> = oldest_first(&refs).iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["early", "late", "undated"]);
}

#[test]
fn announces_only_new_unlocks() {
    let before = GameAchievements::from_list(&[a("old", Some("2024-01-01T00:00:00Z"), 1.0, 0)]);
    let list = vec![
        a("old", Some("2024-01-01T00:00:00Z"), 1.0, 0),
        a("new1", Some("2024-05-01T00:00:00Z"), 1.0, 0),
        a("locked", None, 1.0, 0),
    ];
    let fresh = new_unlocks(&before, &list);
    assert_eq!(fresh.len(), 1);
    let id = GameId::new(Runner::Gog, "1");
    let n = unlock_notice(&id, "Hades", &fresh).unwrap();
    assert_eq!(n.title_key, Some("shell.notice.achievement_unlocked"));
    assert_eq!(n.message.as_deref(), Some("NEW1"));
    assert!(unlock_notice(&id, "Hades", &[]).is_none());
    let many: Vec<Achievement> = (0..5)
        .map(|i| a(&format!("n{i}"), Some(""), 1.0, 0))
        .collect();
    let refs: Vec<&Achievement> = many.iter().collect();
    let n = unlock_notice(&id, "Hades", &refs).unwrap();
    assert_eq!(
        n.message_key,
        Some("shell.notice.achievements_unlocked_more_message")
    );
    assert!(n.args.contains(&("more", "2".into())));
}

#[test]
fn tracks_beaten_and_mastered_flags() {
    let prog = Achievement {
        kind: Some(irori_core::AchievementKind::Progression),
        hardcore_unlocked_at: Some("2026-01-01T00:00:00Z".into()),
        ..a("p1", Some("2026-01-01T00:00:00Z"), 50.0, 5)
    };
    let win = Achievement {
        kind: Some(irori_core::AchievementKind::WinCondition),
        hardcore_unlocked_at: Some("2026-01-02T00:00:00Z".into()),
        ..a("w1", Some("2026-01-02T00:00:00Z"), 20.0, 25)
    };
    let missable_locked = Achievement {
        kind: Some(irori_core::AchievementKind::Missable),
        ..a("m1", None, 10.0, 10)
    };
    let missable_hc = Achievement {
        kind: Some(irori_core::AchievementKind::Missable),
        hardcore_unlocked_at: Some("2026-01-03T00:00:00Z".into()),
        ..a("m1", Some("2026-01-03T00:00:00Z"), 10.0, 10)
    };

    // All progression + win unlocked, missable still locked -> beaten but not mastered.
    let beaten_only = GameAchievements::from_list(&[prog.clone(), win.clone(), missable_locked]);
    assert!(beaten_only.beaten);
    assert!(!beaten_only.mastered);
    assert!(!beaten_only.is_mastered());
    assert!(!beaten_only.is_perfect());

    // All unlocked in hardcore -> both beaten and mastered.
    let mastered = GameAchievements::from_list(&[prog, win, missable_hc]);
    assert!(mastered.beaten);
    assert!(mastered.mastered);
    assert!(mastered.is_mastered());
    assert!(mastered.is_perfect());
}

#[test]
fn live_poll_interval_uses_fast_cadence_with_backoff() {
    assert_eq!(
        live_poll_interval(Runner::Xbox, Source::Store, 0),
        LIVE_XBOX_OK
    );
    assert_eq!(
        live_poll_interval(Runner::Xbox, Source::Store, 1),
        LIVE_XBOX_RETRY
    );
    assert_eq!(
        live_poll_interval(Runner::Xbox, Source::Files, 0),
        LIVE_FILES
    );
    assert_eq!(
        live_poll_interval(Runner::Steam, Source::Store, 0),
        LIVE_STEAM_AURELIA_OK
    );
    assert_eq!(
        live_poll_interval(Runner::Steam, Source::Store, 1),
        LIVE_STEAM_AURELIA_RETRY
    );
    assert_eq!(
        live_poll_interval(Runner::Legendary, Source::Store, 0),
        LIVE_EPIC_OK
    );
    assert_eq!(
        live_poll_interval(Runner::Legendary, Source::Store, 1),
        std::time::Duration::from_secs(60)
    );
    assert_eq!(
        live_poll_interval(Runner::Legendary, Source::Store, 4),
        LIVE_EPIC_MAX
    );
    assert_eq!(
        live_poll_interval(Runner::GameJolt, Source::Store, 0),
        LIVE_STORE
    );
}

#[test]
fn native_unlock_overlay_detection_avoids_duplicate_popups() {
    let steam_stats =
        irori_core::AchievementSignal::Files(vec!["/steam/UserGameStats_1_620.bin".into()]);
    assert!(has_native_unlock_overlay(
        &Runner::Steam,
        &steam_stats,
        false,
        false
    ));
    assert!(!has_native_unlock_overlay(
        &Runner::Steam,
        &irori_core::AchievementSignal::None,
        false,
        false
    ));
    assert!(has_native_unlock_overlay(
        &Runner::Xbox,
        &irori_core::AchievementSignal::None,
        false,
        true
    ));
    assert!(!has_native_unlock_overlay(
        &Runner::Xbox,
        &irori_core::AchievementSignal::None,
        false,
        false
    ));
    assert!(has_native_unlock_overlay(
        &Runner::Emulation,
        &irori_core::AchievementSignal::None,
        false,
        false
    ));
    assert!(!has_native_unlock_overlay(
        &Runner::Emulation,
        &irori_core::AchievementSignal::None,
        true,
        false
    ));
    let rpcs3 = irori_core::AchievementSignal::Files(vec!["/rpcs3/trophy/TROPUSR.DAT".into()]);
    let xenia = irori_core::AchievementSignal::Files(vec!["/xenia/4D5307E6.gpd".into()]);
    assert!(has_native_unlock_overlay(
        &Runner::Emulation,
        &rpcs3,
        false,
        false
    ));
    assert!(!has_native_unlock_overlay(
        &Runner::Emulation,
        &xenia,
        false,
        false
    ));
    assert!(!has_native_unlock_overlay(
        &Runner::Gog,
        &irori_core::AchievementSignal::Events,
        false,
        true
    ));
}

#[tokio::test]
async fn record_batch_with_summaries_merges_totals_and_preserves_history() {
    let dir = tempfile::tempdir().unwrap();
    let store = AchievementStore::at(dir.path().join("achievements.json"));

    // Seed one game with full achievement history first.
    let key_played = GameId::new(Runner::Emulation, "gb:played").key();
    store
        .record_answer(
            key_played.clone(),
            &vec![a("1", Some("2026-01-01T00:00:00Z"), 10.0, 25)].into(),
        )
        .await;

    // Batch summary updates counts & mastered flag while keeping prior history.
    let key_new = GameId::new(Runner::Emulation, "snes:ct").key();
    let mut summaries = HashMap::new();
    summaries.insert(
        key_played.clone(),
        irori_core::AchievementSummary {
            total: 20,
            unlocked: 20,
            hardcore: 20,
            beaten: true,
            mastered: true,
        },
    );
    summaries.insert(
        key_new.clone(),
        irori_core::AchievementSummary {
            total: 40,
            unlocked: 10,
            hardcore: 5,
            beaten: true,
            mastered: false,
        },
    );
    store
        .record_batch_with_summaries(HashMap::new(), summaries)
        .await;

    let idx = store.current().await;
    let played = idx.games.get(&key_played).unwrap();
    assert_eq!(played.total, 20);
    assert_eq!(played.unlocked, 20);
    assert_eq!(played.hardcore, 20);
    assert!(played.beaten);
    assert!(played.mastered);
    assert_eq!(played.history.len(), 1);
    assert_eq!(played.history[0].id, "1");

    let new_game = idx.games.get(&key_new).unwrap();
    assert_eq!(new_game.total, 40);
    assert_eq!(new_game.unlocked, 10);
    assert_eq!(new_game.hardcore, 5);
    assert!(new_game.beaten);
    assert!(!new_game.mastered);
}

fn local(identity: &str, id: &str, partial: bool) -> Answer {
    let mut achievement = a(id, Some("2026-01-02T00:00:00Z"), 1.0, 0);
    achievement.partial_catalogue = partial;
    Answer {
        identity: Some(identity.into()),
        partial,
        list: Arc::new(vec![achievement]),
    }
}

#[tokio::test]
async fn partial_records_count_unlocks_without_inventing_a_perfect_game() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("index.json");
    std::fs::write(&path, r#"{"games":{"legacy":{"unlocked":2,"total":4}}}"#).unwrap();
    let store = AchievementStore::at(path.clone());
    let partial = local("480:alice", "win", true);
    store
        .record_batch_with_summaries(
            HashMap::from([("game".to_string(), partial.clone())]),
            HashMap::new(),
        )
        .await;
    let loaded = AchievementStore::at(path).current().await;
    let totals = loaded.totals(|_| true, 10);
    assert_eq!((totals.games, totals.unlocked, totals.perfect), (2, 3, 0));
    assert_eq!(
        (totals.total, totals.known_unlocked, totals.partial_games),
        (4, 2, 1)
    );
    assert!(loaded.games["game"].partial);
    assert!(!loaded.games["legacy"].partial);
    assert!(!loaded.games["game"].is_perfect());
    let complete = local("480:alice", "WIN", false);
    let before = store.record_answer("game".into(), &complete).await.unwrap();
    assert!(new_unlocks(&before, &complete.list).is_empty());
    let index = store.cached();
    assert_eq!(index.games["game"].history.len(), 1);
    assert!(index.games["game"].is_perfect());
    assert_eq!(index.totals(|_| true, 10).partial_games, 0);
}

#[tokio::test]
async fn profile_and_app_id_changes_archive_history_and_seed_a_quiet_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let store = AchievementStore::at(dir.path().join("index.json"));
    for (identity, id) in [
        ("480:alice", "A"),
        ("480:bob", "B"),
        ("481:bob", "C"),
        ("480:alice", "D"),
    ] {
        let answer = local(identity, id, true);
        let before = store.record_answer("game".into(), &answer).await;
        if id == "D" {
            // An inactive profile coming back must not replay its earlier history.
            let previous = before.unwrap();
            assert!(new_unlocks(&previous, &local(identity, "A", true).list).is_empty());
            assert_eq!(new_unlocks(&previous, &answer.list).len(), 1);
        } else {
            assert!(before.is_none());
        }
    }
    let loaded = AchievementStore::at(store.path.clone()).current().await;
    assert_eq!(
        loaded.games["game"].unlocked_ids,
        BTreeSet::from(["a".to_string(), "d".to_string()])
    );
    assert_eq!(loaded.archived["game"].len(), 2);
    assert_eq!(loaded.archived["game"]["480:bob"].history[0].id, "B");
    assert_eq!(loaded.totals(|_| true, 10).games, 1);
}

#[tokio::test]
async fn failed_write_retries_once_and_identical_answers_do_not_replace_the_index() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("index.json");
    std::fs::create_dir(&path).unwrap();
    let store = AchievementStore::at(path.clone());
    let answer = local("480:alice", "WIN", true);
    store.record_answer("game".into(), &answer).await;
    let first = store.cached();
    assert!(store.dirty.load(std::sync::atomic::Ordering::Relaxed));
    std::fs::remove_dir(&path).unwrap();
    store.record_answer("game".into(), &answer).await;
    assert!(path.is_file());
    assert!(!store.dirty.load(std::sync::atomic::Ordering::Relaxed));
    std::fs::remove_file(&path).unwrap();
    store
        .record_batch_with_summaries(HashMap::from([("game".into(), answer)]), HashMap::new())
        .await;
    assert!(!path.exists());
    assert!(Arc::ptr_eq(&first, &store.cached()));
}
