use std::collections::HashMap;
use std::sync::Arc;

use irori_core::Runner;

use super::*;

fn snapshot_of(games: Vec<Arc<GameInfo>>, user: &UserData) -> LibrarySnapshot {
    let store_priority =
        irori_settings_schema::settings::UiPrefs::default().effective_store_priority();
    LibrarySnapshot::new(
        1,
        irori_services::copies::group(games, user, true, &store_priority),
        HashMap::new(),
    )
}

#[test]
fn unified_rows_list_tag_matches_manual_additions_and_exclusions() {
    let user = UserData::default();
    let re2 = crate::filter::tests::game(Runner::Steam, "10", "Resident Evil 2", true);
    let l4d = crate::filter::tests::game(Runner::Steam, "20", "Left 4 Dead 2", true);
    let hades = crate::filter::tests::game(Runner::Gog, "30", "Hades", true);
    let celeste = crate::filter::tests::game(Runner::Gog, "40", "Celeste", true);
    let snap = snapshot_of(vec![re2, l4d, hades, celeste], &user);

    let rule_matched = HashSet::from([
        GameId::new(Runner::Steam, "10"),
        GameId::new(Runner::Steam, "20"),
    ]);
    let included = BTreeSet::from(["gog:30".to_owned()]);
    let excluded = BTreeSet::from(["steam:20".to_owned()]);

    let unified = build_unified_rows(&snap, &user, &rule_matched, &included, &excluded);
    assert_eq!(unified.active_count, 2);
    assert_eq!(
        unified.rows,
        vec![
            GameRow::Manual {
                primary_key: "gog:30".into(),
                copy_keys: vec!["gog:30".into()],
                title: "Hades".into(),
                in_search: false,
            },
            GameRow::ByTag {
                primary_key: "steam:10".into(),
                copy_keys: vec!["steam:10".into()],
                title: "Resident Evil 2".into(),
            },
            GameRow::ExcludedHeader {
                count: 1,
                has_rows_above: true,
            },
            GameRow::Excluded {
                primary_key: "steam:20".into(),
                copy_keys: vec!["steam:20".into()],
                title: "Left 4 Dead 2".into(),
            },
        ]
    );
}

#[test]
fn unified_rows_deduplicate_combined_copies_and_filter_hidden_rule_matches() {
    let mut user = UserData::default();
    user.hidden.insert("gog:50".into());

    let steam_hades = crate::filter::tests::game(Runner::Steam, "100", "Hades", true);
    let epic_hades = crate::filter::tests::game(Runner::Legendary, "200", "Hades", false);
    let hidden_game = crate::filter::tests::game(Runner::Gog, "50", "Secret Zombie", false);
    let snap = snapshot_of(vec![steam_hades, epic_hades, hidden_game], &user);

    let rule_matched = HashSet::from([
        GameId::new(Runner::Steam, "100"),
        GameId::new(Runner::Gog, "50"),
    ]);
    // Secondary copy manually included; offline key also included.
    let included = BTreeSet::from(["legendary:200".to_owned(), "epic:offline".to_owned()]);
    let excluded = BTreeSet::new();

    let unified = build_unified_rows(&snap, &user, &rule_matched, &included, &excluded);
    assert_eq!(unified.active_count, 2);
    assert_eq!(
        unified.rows,
        vec![
            GameRow::Manual {
                primary_key: "epic:offline".into(),
                copy_keys: vec!["epic:offline".into()],
                title: "epic:offline".into(),
                in_search: false,
            },
            GameRow::Manual {
                primary_key: "steam:100".into(),
                copy_keys: vec!["steam:100".into(), "legendary:200".into()],
                title: "Hades".into(),
                in_search: false,
            },
        ]
    );
}

#[test]
fn unified_rows_show_excluded_without_divider_when_no_active_games() {
    let user = UserData::default();
    let re2 = crate::filter::tests::game(Runner::Steam, "10", "Resident Evil 2", true);
    let snap = snapshot_of(vec![re2], &user);
    let excluded = BTreeSet::from(["steam:10".to_owned()]);

    let unified = build_unified_rows(&snap, &user, &HashSet::new(), &BTreeSet::new(), &excluded);
    assert_eq!(unified.active_count, 0);
    assert_eq!(
        unified.rows,
        vec![
            GameRow::ExcludedHeader {
                count: 1,
                has_rows_above: false,
            },
            GameRow::Excluded {
                primary_key: "steam:10".into(),
                copy_keys: vec!["steam:10".into()],
                title: "Resident Evil 2".into(),
            },
        ]
    );
}

#[test]
fn search_rows_classify_manual_by_tag_excluded_and_addable_games() {
    let user = UserData::default();
    let g1 = crate::filter::tests::game(Runner::Steam, "1", "Zombie Army", true);
    let g2 = crate::filter::tests::game(Runner::Steam, "2", "Zombie Driver", true);
    let g3 = crate::filter::tests::game(Runner::Steam, "3", "Super Zombie", true);
    let g4 = crate::filter::tests::game(Runner::Steam, "4", "Zombie Night", true);
    let snap = snapshot_of(vec![g1, g2, g3, g4], &user);

    let rule_matched = HashSet::from([GameId::new(Runner::Steam, "1")]);
    let included = BTreeSet::from(["steam:2".to_owned()]);
    let excluded = BTreeSet::from(["steam:4".to_owned()]);

    let rows = build_search_rows(&snap, "zombie", &rule_matched, &included, &excluded);
    // Prefix matches ("Zombie ...") sort before mid-string match ("Super Zombie").
    assert_eq!(
        rows,
        vec![
            GameRow::ByTag {
                primary_key: "steam:1".into(),
                copy_keys: vec!["steam:1".into()],
                title: "Zombie Army".into(),
            },
            GameRow::Manual {
                primary_key: "steam:2".into(),
                copy_keys: vec!["steam:2".into()],
                title: "Zombie Driver".into(),
                in_search: true,
            },
            GameRow::Excluded {
                primary_key: "steam:4".into(),
                copy_keys: vec!["steam:4".into()],
                title: "Zombie Night".into(),
            },
            GameRow::SearchAdd {
                primary_key: "steam:3".into(),
                copy_keys: vec!["steam:3".into()],
                title: "Super Zombie".into(),
            },
        ]
    );
}
