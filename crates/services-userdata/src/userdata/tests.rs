use std::collections::HashMap;
use std::sync::Arc;

use irori_core::GameInfo;

use super::*;
use irori_core::Runner;

#[test]
fn carrying_a_game_over_moves_what_the_user_keeps() {
    let (rom, pc) = ("emulation:abc", "sideload:xyz");
    let mut d = UserData::default();
    d.favourites.insert(rom.into());
    d.recent = vec!["gog:1".into(), rom.into(), pc.into()];
    d.categories
        .entry("RPG".into())
        .or_default()
        .insert(rom.into());
    d.playtime.insert(
        rom.into(),
        PlaytimeRecord {
            total_minutes: 90,
            extra_seconds: 50,
            last_played: Some("2026-05-01T10:00:00+00:00".into()),
            first_played: Some("2025-01-01T10:00:00+00:00".into()),
            ..Default::default()
        },
    );
    d.playtime.insert(
        pc.into(),
        PlaytimeRecord {
            total_minutes: 10,
            extra_seconds: 20,
            last_played: Some("2026-06-01T10:00:00+00:00".into()),
            first_played: None,
            ..Default::default()
        },
    );
    d.overrides.insert(
        rom.into(),
        GameOverrides {
            title: Some("Mine".into()),
            copy_of: Some("gog:1".into()),
            ..Default::default()
        },
    );
    d.ratings.insert(rom.into(), 4);
    d.ratings.insert(pc.into(), 2);
    d.carry_over(rom, pc);

    assert!(d.favourites.contains(pc) && !d.favourites.contains(rom));
    assert_eq!(d.recent, vec!["gog:1".to_string(), pc.to_string()]);
    assert!(d.categories["RPG"].contains(pc));
    let time = &d.playtime[pc];
    assert_eq!((time.total_minutes, time.extra_seconds), (101, 10));
    assert_eq!(
        time.last_played.as_deref(),
        Some("2026-06-01T10:00:00+00:00")
    );
    assert_eq!(
        time.first_played.as_deref(),
        Some("2025-01-01T10:00:00+00:00")
    );
    assert!(!d.playtime.contains_key(rom));
    let o = &d.overrides[pc];
    assert_eq!(o.title.as_deref(), Some("Mine"));
    assert_eq!(o.copy_of, None);
    // What the new entry already had wins.
    assert_eq!(d.ratings.get(pc), Some(&2));
    assert!(!d.ratings.contains_key(rom));
}

#[test]
fn recent_keys_respects_dismissed_even_when_recent_falls_back_to_playtime() {
    let played = |when: &str| PlaytimeRecord {
        total_minutes: 30,
        last_played: Some(when.into()),
        ..Default::default()
    };
    let mut d = UserData::default();
    d.playtime
        .insert("gog:1".into(), played("2026-10-01T10:00:00Z"));
    d.playtime
        .insert("legendary:a".into(), played("2026-10-20T10:00:00Z"));

    // Empty `recent` falls back to `playtime` sorted newest-first.
    assert_eq!(d.recent_keys(), vec!["legendary:a", "gog:1"]);

    // Dismissing a game removes it from the playtime fallback too.
    d.recent_dismissed.insert("legendary:a".into());
    assert_eq!(d.recent_keys(), vec!["gog:1"]);

    // Dismissing the remaining game leaves the list empty instead of resurrecting it.
    d.recent_dismissed.insert("gog:1".into());
    assert!(d.recent_keys().is_empty());

    // Launching a dismissed game again removes it from `recent_dismissed`.
    d.recent_dismissed.remove("gog:1");
    d.recent.insert(0, "gog:1".into());
    assert_eq!(d.recent_keys(), vec!["gog:1"]);
}

#[test]
fn recent_keys_merges_newer_synced_playtime_ahead_of_older_launches() {
    let played = |when: &str| PlaytimeRecord {
        total_minutes: 30,
        last_played: Some(when.into()),
        ..Default::default()
    };
    let mut d = UserData {
        // Launched via Irori earlier.
        recent: vec!["epic:old".into(), "gog:older".into()],
        ..Default::default()
    };
    d.playtime
        .insert("epic:old".into(), played("2026-10-10T10:00:00Z"));
    d.playtime
        .insert("gog:older".into(), played("2026-10-05T10:00:00Z"));
    // Played more recently on Steam (different UTC offset representing 11:00Z)
    // and another game played between the two Irori launches.
    d.playtime
        .insert("steam:620".into(), played("2026-10-10T08:00:00-03:00"));
    d.playtime
        .insert("steam:400".into(), played("2026-10-08T10:00:00+00:00"));

    assert_eq!(
        d.recent_keys(),
        vec!["steam:620", "epic:old", "steam:400", "gog:older"]
    );
}

#[test]
fn recent_keys_preserves_launch_order_when_timestamps_are_absent_or_tied() {
    let mut d = UserData {
        recent: vec!["gog:c".into(), "gog:b".into(), "gog:a".into()],
        ..Default::default()
    };
    assert_eq!(d.recent_keys(), vec!["gog:c", "gog:b", "gog:a"]);

    let same = PlaytimeRecord {
        last_played: Some("2026-10-10T10:00:00Z".into()),
        ..Default::default()
    };
    d.playtime.insert("gog:b".into(), same.clone());
    d.playtime.insert("gog:c".into(), same);
    // Timed entries come first, breaking ties by `recent` launch order; untimed stays after.
    assert_eq!(d.recent_keys(), vec!["gog:c", "gog:b", "gog:a"]);
}

#[test]
fn pinned_games_follow_carry_over_and_deduplicate() {
    let mut d = UserData {
        pinned_games: vec!["gog:1".into(), "emulation:rom".into(), "sideload:pc".into()],
        ..Default::default()
    };
    d.carry_over("emulation:rom", "sideload:pc");
    assert_eq!(
        d.pinned_games,
        vec!["gog:1".to_string(), "sideload:pc".to_string()]
    );
}

#[test]
fn move_pinned_game_reorders_and_preserves_interleaved_entries() {
    let mut d = UserData {
        pinned_games: vec![
            "gog:a".into(),
            "gog:hidden".into(),
            "gog:b".into(),
            "gog:c".into(),
        ],
        ..Default::default()
    };
    assert!(d.move_pinned_game(&["gog:a".into()], &["gog:c".into()]));
    assert_eq!(
        d.pinned_games,
        vec![
            "gog:hidden".to_string(),
            "gog:b".to_string(),
            "gog:c".to_string(),
            "gog:a".to_string(),
        ]
    );
    assert!(d.move_pinned_game(&["gog:a".into()], &["gog:b".into()]));
    assert_eq!(
        d.pinned_games,
        vec![
            "gog:hidden".to_string(),
            "gog:a".to_string(),
            "gog:b".to_string(),
            "gog:c".to_string(),
        ]
    );
    // Moving onto self, overlapping store copies, or an unpinned game is a no-op.
    assert!(!d.move_pinned_game(&["gog:a".into()], &["gog:a".into()]));
    assert!(!d.move_pinned_game(
        &["gog:a".into(), "steam:10".into()],
        &["steam:10".into(), "gog:b".into()],
    ));
    assert!(!d.move_pinned_game(&["gog:missing".into()], &["gog:b".into()]));
    assert!(!d.move_pinned_game(&["gog:a".into()], &["gog:missing".into()]));
    // Reorder matches store copies when the pinned entry uses a secondary copy key.
    assert!(d.move_pinned_game(&["steam:99".into(), "gog:c".into()], &["gog:a".into()],));
    assert_eq!(
        d.pinned_games,
        vec![
            "gog:hidden".to_string(),
            "gog:c".to_string(),
            "gog:a".to_string(),
            "gog:b".to_string(),
        ]
    );
}

#[test]
fn restoring_a_capture_undoes_bulk_edits_exactly() {
    let a = GameId::new(Runner::Gog, "a");
    let b = GameId::new(Runner::Gog, "b");
    let other = GameId::new(Runner::Gog, "other");
    let mut d = UserData::default();
    d.favourites.insert(a.key());
    d.hidden.insert(b.key());
    d.categories
        .insert("RPG".into(), [a.key(), other.key()].into());
    d.categories.insert("Empty".into(), BTreeSet::new());
    d.play_status.insert(
        a.key(),
        PlayStatusRecord {
            status: PlayStatus::Beaten,
            since: "2024-01-01T00:00:00Z".into(),
        },
    );
    let before = d.clone();
    let snap = d.capture(&[a.clone(), b.clone()]);
    assert_eq!(snap.len(), 2);

    // A bulk pass over both games: favourite, unhide, recategorize,
    // new status, and a category made on the way.
    d.favourites.insert(b.key());
    d.hidden.remove(&b.key());
    d.categories.get_mut("RPG").unwrap().remove(&a.key());
    d.categories.get_mut("Empty").unwrap().insert(b.key());
    d.categories.insert("New".into(), [a.key(), b.key()].into());
    d.categories.insert("Made later".into(), BTreeSet::new());
    apply_play_status(
        &mut d,
        &[a.key(), b.key()],
        Some(PlayStatus::Playing),
        "2026-11-04T10:00:00Z",
    );
    // Another game changed meanwhile keeps its change.
    d.favourites.insert(other.key());

    d.restore(&snap);
    let mut expected = before;
    expected.favourites.insert(other.key());
    expected
        .categories
        .insert("Made later".into(), BTreeSet::new());
    assert_eq!(d.favourites, expected.favourites);
    assert_eq!(d.hidden, expected.hidden);
    assert_eq!(d.categories, expected.categories);
    assert_eq!(d.play_status, expected.play_status);
}

fn game(app: &str, store_hidden: bool) -> Arc<GameInfo> {
    Arc::new(GameInfo {
        runner: Some(Runner::Gog),
        app_name: app.into(),
        store_hidden,
        ..Default::default()
    })
}

#[test]
fn ratings_are_clamped_cleared_and_optional_on_disk() {
    let mut data: UserData = serde_json::from_str(r#"{"favourites":["gog:1"]}"#).unwrap();
    assert!(data.ratings.is_empty());
    rate(&mut data, "gog:1".into(), Some(4));
    rate(&mut data, "gog:2".into(), Some(12));
    assert_eq!(data.ratings["gog:1"], 4);
    assert_eq!(data.ratings["gog:2"], MAX_RATING);
    rate(&mut data, "gog:1".into(), Some(0));
    rate(&mut data, "gog:2".into(), None);
    assert!(data.ratings.is_empty());
}

#[test]
fn follows_store_hidden_flags_without_overriding_the_user() {
    let mut data = UserData::default();
    let games = vec![game("1", true), game("2", false)];
    let plan = LibrarySync::plan(&data, &games);
    assert_eq!(plan.new, ["gog:1", "gog:2"]);
    assert_eq!(plan.hide, ["gog:1"]);
    plan.apply(&mut data, "2026-10-23T10:00:00Z");
    assert!(data.hidden.contains("gog:1"));
    assert_eq!(data.first_seen["gog:2"], "2026-10-23T10:00:00Z");
    // Nothing left to do on the next rebuild.
    assert!(LibrarySync::plan(&data, &games).is_empty());

    // The user unhides it here: it stays unhidden.
    data.hidden.remove("gog:1");
    assert!(LibrarySync::plan(&data, &games).is_empty());

    // Unhidden on the store: the import is forgotten.
    data.hidden.insert("gog:1".into());
    let plan = LibrarySync::plan(&data, &[game("1", false), game("2", false)]);
    assert_eq!(plan.unhide, ["gog:1"]);
    plan.apply(&mut data, "later");
    assert!(!data.hidden.contains("gog:1"));
    assert!(data.store_hidden_imported.is_empty());
}

#[test]
fn store_playtime_counts_games_not_their_dlc() {
    // Epic reports Civilization VI's DLC with the base game's time.
    let base = Arc::new(GameInfo {
        app_name: "Kinglet".into(),
        dlcs: vec![irori_core::game::DlcInfo {
            app_name: "KingletAztec".into(),
            title: "Aztec".into(),
            is_installed: true,
            owned: true,
        }],
        ..Default::default()
    });
    let dlc = Arc::new(GameInfo {
        app_name: "KingletNubia".into(),
        is_dlc: true,
        ..Default::default()
    });
    let totals = std::collections::HashMap::from([
        ("Kinglet".to_string(), 2283u64),
        ("KingletAztec".to_string(), 2283),
        ("KingletNubia".to_string(), 248),
        ("Gone".to_string(), 10),
    ]);
    let (kept, dlc) = split_store_playtime(&[base, dlc], &totals);
    assert_eq!(
        kept,
        std::collections::HashMap::from([("Kinglet".to_string(), 2283)])
    );
    assert_eq!(
        dlc.into_iter().collect::<Vec<_>>(),
        ["KingletAztec", "KingletNubia"]
    );
}

#[test]
fn store_playtime_only_ever_raises_totals() {
    let mut data = UserData::default();
    data.playtime.insert(
        "legendary:Fowl".into(),
        PlaytimeRecord {
            total_minutes: 120,
            ..Default::default()
        },
    );
    let totals =
        std::collections::HashMap::from([("Fowl".to_string(), 90u64), ("Sugar".to_string(), 600)]);
    let grown = grown_totals(&data, Runner::Legendary, &totals);
    assert_eq!(grown, [("legendary:Sugar".to_string(), 600)]);
}

#[test]
fn edits_and_combining_reach_every_copy() {
    let groups = HashMap::from([
        (
            "steam:1".to_string(),
            Arc::from(["steam:1".to_string(), "gog:2".to_string()]),
        ),
        (
            "gog:2".to_string(),
            Arc::from(["steam:1".to_string(), "gog:2".to_string()]),
        ),
    ]);
    assert_eq!(
        with_copies(&groups, ["gog:2".to_string(), "epic:3".to_string()]),
        ["steam:1", "gog:2", "epic:3"]
    );

    let mut d = UserData::default();
    d.favourites.insert("gog:2".into());
    d.ratings.insert("steam:1".into(), 4);
    d.ratings.insert("gog:2".into(), 2);
    d.play_status.insert(
        "steam:1".into(),
        PlayStatusRecord {
            status: PlayStatus::Playing,
            since: "2026-01-01T00:00:00Z".into(),
        },
    );
    d.play_status.insert(
        "gog:2".into(),
        PlayStatusRecord {
            status: PlayStatus::Beaten,
            since: "2026-03-01T00:00:00Z".into(),
        },
    );
    d.share_between(&["steam:1".to_string(), "gog:2".to_string()]);
    assert!(d.favourites.contains("steam:1"));
    assert!(!d.hidden.contains("steam:1"));
    assert_eq!(d.play_status("steam:1"), Some(PlayStatus::Beaten));
    assert_eq!(d.ratings["gog:2"], 4, "the default copy's rating");
}

#[test]
fn an_edited_playtime_follows_what_was_counted() {
    let mut data = UserData::default();
    data.playtime.insert(
        "legendary:Fowl".into(),
        PlaytimeRecord {
            total_minutes: 120,
            last_played: Some("2026-10-01T10:00:00Z".into()),
            ..Default::default()
        },
    );
    // Set lower than counted: the store's own total, still below what
    // was counted, doesn't bring it back.
    data.set_playtime("legendary:Fowl", Some(30 * 60));
    assert_eq!(data.playtime["legendary:Fowl"].total_minutes, 30);
    assert_eq!(data.counted_seconds("legendary:Fowl"), 120 * 60);
    assert_eq!(
        data.playtime["legendary:Fowl"].last_played.as_deref(),
        Some("2026-10-01T10:00:00Z")
    );
    let totals = std::collections::HashMap::from([("Fowl".to_string(), 100u64)]);
    assert!(grown_totals(&data, Runner::Legendary, &totals).is_empty());
    // Time played since counts on top of the edit.
    let totals = std::collections::HashMap::from([("Fowl".to_string(), 150u64)]);
    assert_eq!(
        grown_totals(&data, Runner::Legendary, &totals),
        [("legendary:Fowl".to_string(), 150)]
    );
    // A game never played can be given time, and the edit undone.
    data.set_playtime("gog:2", Some(90));
    assert_eq!(data.playtime["gog:2"].extra_seconds, 30);
    data.set_playtime("gog:2", None);
    assert_eq!(data.counted_seconds("gog:2"), 0);
    assert!(!data.playtime_adjust.contains_key("gog:2"));
    // Carried over with the time.
    data.carry_over("legendary:Fowl", "sideload:x");
    assert_eq!(data.playtime_adjust["sideload:x"], -90 * 60);
    assert_eq!(data.counted_seconds("sideload:x"), 120 * 60);
}

#[test]
fn store_last_played_only_moves_forward_for_games() {
    let mut data = UserData::default();
    data.playtime.insert(
        "launchers:xbox:Old".into(),
        PlaytimeRecord {
            last_played: Some("2026-10-01T10:00:00Z".into()),
            ..Default::default()
        },
    );
    let game = |app: &str, is_dlc| {
        Arc::new(GameInfo {
            app_name: app.into(),
            is_dlc,
            ..Default::default()
        })
    };
    let games = [
        game("xbox:Old", false),
        game("xbox:New", false),
        game("xbox:Dlc", true),
    ];
    let times = std::collections::HashMap::from([
        // Earlier than Irori's own session: kept as it is.
        ("xbox:Old".to_string(), "2026-09-01T10:00:00Z".to_string()),
        // Xbox's seven fractional digits.
        (
            "xbox:New".to_string(),
            "2026-10-08T01:55:12.4411936Z".to_string(),
        ),
        ("xbox:Dlc".to_string(), "2026-10-09T00:00:00Z".to_string()),
        ("xbox:Gone".to_string(), "2026-10-09T00:00:00Z".to_string()),
        ("xbox:Bad".to_string(), "yesterday".to_string()),
    ]);
    let later = later_last_played(&data, Runner::Launchers, &games, &times);
    assert_eq!(
        later,
        [(
            "launchers:xbox:New".to_string(),
            "2026-10-08T01:55:12Z".to_string()
        )]
    );
    let mut newer = times.clone();
    newer.insert("xbox:Old".into(), "2026-10-02T00:00:00Z".into());
    let later = later_last_played(&data, Runner::Launchers, &games, &newer);
    assert_eq!(later.len(), 2);
    assert_eq!(later[1].0, "launchers:xbox:Old");
}

#[test]
fn play_status_keeps_its_date_until_it_changes() {
    let mut data = UserData::default();
    let keys = ["gog:1".to_string()];
    apply_play_status(&mut data, &keys, Some(PlayStatus::Playing), "monday");
    apply_play_status(&mut data, &keys, Some(PlayStatus::Playing), "tuesday");
    assert_eq!(data.play_status["gog:1"].since, "monday");
    apply_play_status(&mut data, &keys, Some(PlayStatus::Beaten), "friday");
    assert_eq!(
        data.play_status["gog:1"],
        PlayStatusRecord {
            status: PlayStatus::Beaten,
            since: "friday".into()
        }
    );
    apply_play_status(&mut data, &keys, None, "later");
    assert!(data.play_status.is_empty());
    // Every real change was kept; setting the same status again wasn't.
    let kept: Vec<_> = data.status_history["gog:1"]
        .iter()
        .map(|c| (c.at.as_str(), c.status))
        .collect();
    assert_eq!(
        kept,
        [
            ("monday", Some(PlayStatus::Playing)),
            ("friday", Some(PlayStatus::Beaten)),
            ("later", None)
        ]
    );
}

#[test]
fn games_without_a_status_count_as_played_from_their_playtime() {
    let mut data = UserData::default();
    data.playtime.insert(
        "gog:1".into(),
        PlaytimeRecord {
            total_minutes: 30,
            ..Default::default()
        },
    );
    assert_eq!(data.effective_status("gog:1"), EffectiveStatus::Played);
    assert_eq!(data.effective_status("gog:2"), EffectiveStatus::NotPlayed);
    apply_play_status(
        &mut data,
        &["gog:1".into()],
        Some(PlayStatus::OnHold),
        "now",
    );
    assert_eq!(data.effective_status("gog:1"), EffectiveStatus::OnHold);
}

#[test]
fn older_library_files_read_without_statuses() {
    let data: UserData = serde_json::from_str(r#"{"favourites":["gog:1"]}"#).unwrap();
    assert!(data.play_status.is_empty() && data.backlog_goals.is_empty());
    let mut data = data;
    data.backlog_goals.insert(2026, 12);
    apply_play_status(
        &mut data,
        &["gog:1".into()],
        Some(PlayStatus::PlanToPlay),
        "now",
    );
    let text = serde_json::to_string(&data).unwrap();
    assert!(text.contains(r#""backlog_goals":{"2026":12}"#), "{text}");
    assert!(text.contains(r#""status":"planToPlay""#), "{text}");
    let back: UserData = serde_json::from_str(&text).unwrap();
    assert_eq!(back.play_status, data.play_status);
    assert_eq!(back.backlog_goals, data.backlog_goals);
}

#[test]
fn a_game_the_user_hid_themselves_is_never_unhidden() {
    let mut data = UserData::default();
    data.hidden.insert("gog:1".into());
    let plan = LibrarySync::plan(&data, &[game("1", true)]);
    assert!(plan.hide.is_empty());
    plan.apply(&mut data, "now");
    let plan = LibrarySync::plan(&data, &[game("1", false)]);
    assert!(plan.unhide.is_empty());
    assert!(data.hidden.contains("gog:1"));
}

#[test]
fn category_looks_follow_renames_and_order_pinned_categories_first() {
    use crate::smart_categories::{Match, Rule};
    let mut d = UserData::default();
    d.categories.insert("RPG".into(), BTreeSet::new());
    d.categories.insert("Arcade".into(), BTreeSet::new());
    let smart = SmartCategory::new(
        "Big RPGs",
        Match::All,
        vec![Rule::Category {
            names: ["RPG".to_string()].into(),
        }],
        vec![],
    );
    d.smart_categories.insert("s-1".into(), smart);
    let pinned = CategoryLook {
        pinned: true,
        colour: Some("green".into()),
        ..Default::default()
    };
    assert!(set_look(
        &mut d,
        &CategoryRef::Manual("RPG".into()),
        pinned.clone()
    ));
    assert!(!set_look(
        &mut d,
        &CategoryRef::Manual("RPG".into()),
        pinned.clone()
    ));
    assert!(!set_look(
        &mut d,
        &CategoryRef::Manual("Gone".into()),
        pinned.clone()
    ));
    assert!(set_look(
        &mut d,
        &CategoryRef::Smart("s-1".into()),
        pinned.clone()
    ));
    let order: Vec<String> = d
        .categories_in_order()
        .into_iter()
        .map(|(_, n)| n)
        .collect();
    assert_eq!(order, ["Big RPGs", "RPG", "Arcade"]);

    rename_category(&mut d, "RPG", "Role-playing");
    assert_eq!(d.category_looks["Role-playing"], pinned);
    assert!(!d.category_looks.contains_key("RPG"));
    assert_eq!(
        d.smart_categories["s-1"].rules[0].rule,
        Some(Rule::Category {
            names: ["Role-playing".to_string()].into()
        })
    );
    // Taking the look off removes the entry.
    let manual = CategoryRef::Manual("Role-playing".into());
    assert!(set_look(&mut d, &manual, CategoryLook::default()));
    assert!(d.category_looks.is_empty());
    assert_eq!(d.category_name(&manual), Some("Role-playing"));
    assert_eq!(
        d.category_name(&CategoryRef::Smart("s-1".into())),
        Some("Big RPGs")
    );
}

#[test]
fn a_one_note_a_day_journal_is_read_and_written_in_the_new_shape() {
    let old = r#"{"favourites":["gog:1"],"journal":{"gog:1":{"2026-11-01":{"text":"Old note","updated":"2026-11-01T20:00:00Z"}}}}"#;
    let mut d: UserData = serde_json::from_str(old).unwrap();
    d.migrate();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
    assert_eq!(d.journal_day("gog:1", day)[0].text, "Old note");
    assert!(d.journal_note("gog:1", "day-2026-11-01").is_some());
    let written = serde_json::to_value(&d).unwrap();
    assert!(written["journal_notes"]["gog:1"]["2026-11-01"].is_array());
    // The older key stays, for an older Irori.
    assert_eq!(
        written["journal"]["gog:1"]["2026-11-01"]["text"],
        "Old note"
    );
    assert_eq!(written["favourites"][0], "gog:1");
}

#[test]
fn a_library_file_round_trips_and_keeps_what_an_older_irori_edited() {
    let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 2).unwrap();
    let mut d = UserData::default();
    for (time, text) in [((20, 5), "Found the lift"), ((21, 40), "Beat the knight")] {
        journal::put(
            &mut d.journal,
            "gog:1",
            day,
            JournalEntry {
                time: chrono::NaiveTime::from_hms_opt(time.0, time.1, 0),
                text: text.into(),
                ..Default::default()
            },
            "2026-11-02T22:00:00Z",
        );
    }
    // As `UserDataService::update_if` writes it.
    d.legacy_journal = journal::mirror(&d.journal);
    let mut file = serde_json::to_value(&d).unwrap();
    // An older Irori sees one note with both texts.
    let older: LegacyJournal = serde_json::from_value(file["journal"].clone()).unwrap();
    assert_eq!(
        older["gog:1"][&day].text,
        "20:05\nFound the lift\n\n21:40\nBeat the knight"
    );
    // Read back unchanged.
    let mut back: UserData = serde_json::from_value(file.clone()).unwrap();
    back.migrate();
    assert_eq!(back.journal, d.journal);

    // An older Irori edits the day. Whether `journal_notes` (which it
    // doesn't know) is still there or its rewrite dropped it, the edit
    // is kept.
    file["journal"]["gog:1"]["2026-11-02"]["text"] = "Found the lift; beat the knight twice".into();
    let mut edited: UserData = serde_json::from_value(file.clone()).unwrap();
    edited.migrate();
    let notes = edited.journal_day("gog:1", day);
    assert_eq!(notes.len(), 3);
    assert_eq!(notes[0].text, "Found the lift; beat the knight twice");
    assert_eq!(notes[1].text, "Found the lift");
    file.as_object_mut().unwrap().remove("journal_notes");
    let mut rewritten: UserData = serde_json::from_value(file).unwrap();
    rewritten.migrate();
    assert_eq!(
        rewritten.journal_day("gog:1", day)[0].text,
        "Found the lift; beat the knight twice"
    );
}

#[test]
fn excludes_and_restores_games_in_smart_category() {
    let mut d = UserData::default();
    let smart = SmartCategory::new("Souls", crate::Match::Any, vec![], vec![]);
    d.smart_categories.insert("s-souls".into(), smart);

    assert!(exclude_smart_game(&mut d, "s-souls", "steam:570"));
    // Inserting the same key again or an empty key is a no-op.
    assert!(!exclude_smart_game(&mut d, "s-souls", "steam:570"));
    assert!(!exclude_smart_game(&mut d, "s-souls", ""));
    assert!(
        d.smart_categories["s-souls"]
            .excluded_games
            .contains("steam:570")
    );

    assert!(restore_smart_game(&mut d, "s-souls", "steam:570"));
    assert!(!restore_smart_game(&mut d, "s-souls", "steam:570"));
    assert!(
        !d.smart_categories["s-souls"]
            .excluded_games
            .contains("steam:570")
    );

    // Missing or unreadable smart categories are safe no-ops.
    assert!(!exclude_smart_game(&mut d, "s-missing", "steam:570"));
    let unreadable: SmartCategory =
        serde_json::from_value(serde_json::json!({"name": "Future", "rules": "not-an-array"}))
            .unwrap();
    assert!(unreadable.is_unreadable());
    d.smart_categories.insert("s-future".into(), unreadable);
    assert!(!exclude_smart_game(&mut d, "s-future", "steam:570"));
    assert!(!restore_smart_game(&mut d, "s-future", "steam:570"));
}

#[test]
fn hybrid_collection_mutations_and_bulk_snapshot_undo() {
    let mut d = UserData::default();
    let mut smart = SmartCategory::new("Souls", crate::Match::Any, vec![], vec![]);
    smart.manual_only = true;
    d.smart_categories.insert("s-souls".into(), smart);

    let before = d.capture_keys(vec!["steam:10".into(), "gog:20".into()]);

    // Add one manually (pinned) and one by clearing exclusion.
    assert!(add_smart_games(
        &mut d,
        "s-souls",
        &[("steam:10".into(), vec!["steam:10".into()], true)],
    ));
    assert!(
        d.smart_categories["s-souls"]
            .included_games
            .contains("steam:10")
    );

    // Removing a manual-only game clears included_games without polluting excluded_games.
    assert!(remove_smart_games(
        &mut d,
        "s-souls",
        &[("steam:10".into(), vec!["steam:10".into()], false)],
    ));
    assert!(d.smart_categories["s-souls"].included_games.is_empty());
    assert!(d.smart_categories["s-souls"].excluded_games.is_empty());

    // Removing a rule-matched game inserts into excluded_games, then BulkSnapshot restores both.
    assert!(add_smart_games(
        &mut d,
        "s-souls",
        &[("steam:10".into(), vec!["steam:10".into()], true)],
    ));
    assert!(remove_smart_games(
        &mut d,
        "s-souls",
        &[("gog:20".into(), vec!["gog:20".into()], true)],
    ));
    assert!(
        d.smart_categories["s-souls"]
            .included_games
            .contains("steam:10")
    );
    assert!(
        d.smart_categories["s-souls"]
            .excluded_games
            .contains("gog:20")
    );

    d.restore(&before);
    assert!(d.smart_categories["s-souls"].included_games.is_empty());
    assert!(d.smart_categories["s-souls"].excluded_games.is_empty());
}

#[test]
fn bulk_snapshot_restores_metadata_overrides() {
    let mut d = UserData::default();
    let a = GameId::new(irori_core::Runner::Gog, "1");
    let b = GameId::new(irori_core::Runner::Gog, "2");
    let untouched = GameId::new(irori_core::Runner::Gog, "3");
    d.overrides.insert(
        a.key(),
        GameOverrides {
            developer: Some("Supergiant".into()),
            genres: Some(vec!["Action".into()]),
            ..Default::default()
        },
    );
    d.overrides.insert(
        untouched.key(),
        GameOverrides {
            developer: Some("Valve".into()),
            ..Default::default()
        },
    );

    let before = d.capture(&[a.clone(), b.clone()]);
    let edit = irori_core::MetadataEdit {
        developer: Some(Some("New Studio".into())),
        publisher: Some(Some("New Pub".into())),
        genres: Some(Some(vec!["RPG".into()])),
    };
    edit_overrides(&mut d, &a.key(), |o| edit.apply(o));
    edit_overrides(&mut d, &b.key(), |o| edit.apply(o));
    assert_eq!(
        d.overrides[&a.key()].developer.as_deref(),
        Some("New Studio")
    );
    assert_eq!(d.overrides[&b.key()].publisher.as_deref(), Some("New Pub"));

    d.restore(&before);
    assert_eq!(
        d.overrides[&a.key()].developer.as_deref(),
        Some("Supergiant")
    );
    assert_eq!(d.overrides[&a.key()].publisher, None);
    assert_eq!(d.overrides[&a.key()].genres, Some(vec!["Action".into()]));
    assert!(!d.overrides.contains_key(&b.key()));
    assert_eq!(
        d.overrides[&untouched.key()].developer.as_deref(),
        Some("Valve")
    );
}

#[test]
fn pure_userdata_mutations_emit_user_data_changed_not_game_changed() {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let dir = DIR.get_or_init(|| tempfile::tempdir().expect("tempdir"));
    let _ = irori_core::Paths::init(irori_core::Paths::under(dir.path()));

    let bus = irori_core::EventBus::new();
    let mut rx = bus.subscribe();
    let svc = UserDataService::load(bus);
    let id = GameId::new(Runner::Gog, "rating-event-test");

    // Pure user-data annotations must emit Event::UserDataChanged, never Event::GameChanged.
    svc.set_rating(&id, Some(4));
    assert_eq!(rx.try_recv().unwrap(), irori_core::Event::UserDataChanged);

    svc.set_rating(&id, None);
    assert_eq!(rx.try_recv().unwrap(), irori_core::Event::UserDataChanged);

    svc.set_favourite(&id, true);
    assert_eq!(rx.try_recv().unwrap(), irori_core::Event::UserDataChanged);

    svc.set_play_status(&id, Some(PlayStatus::Playing));
    assert_eq!(rx.try_recv().unwrap(), irori_core::Event::UserDataChanged);

    svc.set_category(&id, "RPG", true);
    assert_eq!(rx.try_recv().unwrap(), irori_core::Event::UserDataChanged);

    svc.set_hidden(&id, true);
    assert_eq!(rx.try_recv().unwrap(), irori_core::Event::UserDataChanged);

    // Mutations that alter overrides still emit Event::GameChanged so the library rebuilds.
    svc.set_overrides(
        &id,
        GameOverrides {
            title: Some("Custom Title".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        rx.try_recv().unwrap(),
        irori_core::Event::GameChanged(id.clone())
    );

    // Unscoped user-data updates still emit Event::SettingsChanged.
    svc.create_category("Backlog");
    assert_eq!(rx.try_recv().unwrap(), irori_core::Event::SettingsChanged);

    assert!(rx.try_recv().is_err());
}
