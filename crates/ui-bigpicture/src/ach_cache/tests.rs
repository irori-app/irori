use super::*;

fn mk(id: &str, name: &str, rarity: f32, unlocked: Option<&str>) -> Achievement {
    Achievement {
        id: id.into(),
        name: name.into(),
        visible: true,
        rarity,
        unlocked_at: unlocked.map(String::from),
        ..Default::default()
    }
}

#[test]
fn cache_groups_by_set_and_maps_gamepad_item_indices() {
    let base = AchievementGroup {
        id: "base".into(),
        name: "Base Game".into(),
        order: 0,
        ..Default::default()
    };
    let dlc = AchievementGroup {
        id: "dlc".into(),
        name: "Expansion".into(),
        dlc_app_id: Some("200".into()),
        order: 1,
        achievable: Some(false),
        ..Default::default()
    };
    let list = Arc::new(vec![
        Achievement {
            group: Some(base.clone()),
            points: 10,
            hardcore_unlocked_at: Some("2026-12-01T10:00:00Z".into()),
            ..mk("a1", "Alpha", 50.0, Some("2026-12-01T10:00:00Z"))
        },
        Achievement {
            group: Some(base),
            points: 25,
            ..mk("a2", "Beta", 15.0, None)
        },
        Achievement {
            group: Some(dlc),
            points: 50,
            ..mk("a3", "Gamma", 5.0, None)
        },
    ]);

    let mut cache = AchCache::default();
    cache.sync(
        1,
        Some(&list),
        AchievementFilter::All,
        None,
        AchievementSort::Suggested,
    );
    assert_eq!(cache.total_count, 3);
    assert_eq!(cache.unlocked_count, 1);
    assert_eq!(cache.hardcore_count, 1);
    assert_eq!(cache.points_total, 85);
    assert_eq!(cache.points_unlocked, 10);
    assert_eq!(cache.sets.len(), 2);
    // Expected rows: Set(0), Item(0, a1), Item(1, a2), Set(1), Item(2, a3)
    assert_eq!(
        cache.rows.as_slice(),
        &[
            AchRow::Set(0),
            AchRow::Item {
                item_ix: 0,
                ach_ix: 0
            },
            AchRow::Item {
                item_ix: 1,
                ach_ix: 1
            },
            AchRow::Set(1),
            AchRow::Item {
                item_ix: 2,
                ach_ix: 2
            },
        ]
    );
    assert_eq!(cache.item_len(), 3);
    assert_eq!(cache.scroll_target(0), 0);
    assert_eq!(cache.scroll_target(1), 2);
    assert_eq!(cache.scroll_target(2), 4);
    assert_eq!(
        cache.achievement_at(2, Some(&list)).map(|a| a.id.as_str()),
        Some("a3")
    );

    // Filtering to Unlocked omits the empty DLC set heading.
    cache.sync(
        1,
        Some(&list),
        AchievementFilter::Unlocked,
        None,
        AchievementSort::Suggested,
    );
    assert_eq!(
        cache.rows.as_slice(),
        &[
            AchRow::Set(0),
            AchRow::Item {
                item_ix: 0,
                ach_ix: 0
            }
        ]
    );
    assert_eq!(cache.item_len(), 1);
}

#[test]
fn cache_keeps_flat_list_when_single_or_no_sets() {
    let list = Arc::new(vec![
        mk("u1", "Unlocked", 68.5, Some("2026-12-01T10:00:00Z")),
        mk("l1", "Rare", 4.2, None),
        mk("h1", "Common Locked", 14.0, None),
    ]);
    let mut cache = AchCache::default();
    cache.sync(
        1,
        Some(&list),
        AchievementFilter::Locked,
        None,
        AchievementSort::Suggested,
    );
    assert!(cache.sets.is_empty());
    // Locked sorted by rarity descending: h1 (14.0) before l1 (4.2).
    assert_eq!(
        cache.rows.as_slice(),
        &[
            AchRow::Item {
                item_ix: 0,
                ach_ix: 2
            },
            AchRow::Item {
                item_ix: 1,
                ach_ix: 1
            },
        ]
    );
    assert_eq!(
        cache.achievement_at(0, Some(&list)).map(|a| a.id.as_str()),
        Some("h1")
    );
}

#[test]
fn cache_sorts_by_rarest_points_and_name() {
    let list = Arc::new(vec![
        Achievement {
            points: 10,
            ..mk("a", "Zeta", 40.0, Some("2026-12-01T10:00:00Z"))
        },
        Achievement {
            points: 50,
            ..mk("b", "Alpha", 4.5, None)
        },
        Achievement {
            points: 25,
            ..mk("c", "Mid", 12.0, None)
        },
    ]);
    let mut cache = AchCache::default();
    cache.sync(
        1,
        Some(&list),
        AchievementFilter::All,
        None,
        AchievementSort::Rarest,
    );
    assert_eq!(
        cache.achievement_at(0, Some(&list)).map(|a| a.id.as_str()),
        Some("b")
    );
    cache.sync(
        1,
        Some(&list),
        AchievementFilter::All,
        None,
        AchievementSort::Points,
    );
    assert_eq!(
        cache.achievement_at(0, Some(&list)).map(|a| a.id.as_str()),
        Some("b")
    );
    assert_eq!(
        cache.achievement_at(1, Some(&list)).map(|a| a.id.as_str()),
        Some("c")
    );
    cache.sync(
        1,
        Some(&list),
        AchievementFilter::All,
        None,
        AchievementSort::Name,
    );
    assert_eq!(
        cache.achievement_at(0, Some(&list)).map(|a| a.id.as_str()),
        Some("b")
    );
    assert_eq!(
        cache.achievement_at(2, Some(&list)).map(|a| a.id.as_str()),
        Some("a")
    );
}
